"""QLoRA of a chat model on KAgent's training file (training.md section 9).

Run by KAgent inside the training environment: `python train_qlora.py --config train_config.json [--resume <checkpoint>]`.
It talks to KAgent through stdout, one JSON object per line: start, loss, checkpoint, done, error.
Pause: KAgent creates the file named by `pauseFile`; after the next checkpoint is saved this script stops and exits with code 75.
Resume: KAgent starts it again with `--resume <newest checkpoint>`.
"""

import argparse
import glob
import json
import os
import sys

EXIT_PAUSED = 75


def emit(**event):
    print(json.dumps(event), flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", required=True)
    ap.add_argument("--resume")
    args = ap.parse_args()
    cfg = json.load(open(args.config))

    from unsloth import FastLanguageModel
    from unsloth.chat_templates import train_on_responses_only
    from datasets import load_dataset
    from trl import SFTConfig, SFTTrainer
    from transformers import TrainerCallback

    model, tokenizer = FastLanguageModel.from_pretrained(
        model_name=cfg["base"], max_seq_length=cfg["seqlen"], load_in_4bit=True, dtype=None
    )
    model = FastLanguageModel.get_peft_model(
        model,
        r=cfg["loraR"],
        target_modules=["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
        lora_alpha=cfg["loraR"],
        lora_dropout=0,
        bias="none",
        use_gradient_checkpointing="unsloth",
        random_state=3407,
    )

    # The base's own chat template turns each conversation into text; the loss is taken on the assistant's turns only.
    dataset = load_dataset("json", data_files=cfg["dataset"], split="train")
    dataset = dataset.map(
        lambda batch: {"text": [tokenizer.apply_chat_template(m, tokenize=False, add_generation_prompt=False) for m in batch["messages"]]},
        batched=True,
        remove_columns=dataset.column_names,
    )

    class Control(TrainerCallback):
        paused = False

        def on_train_begin(self, a, state, control, **kw):
            emit(event="start", total=int(state.max_steps))

        def on_log(self, a, state, control, logs=None, **kw):
            if logs and "loss" in logs:
                emit(event="loss", step=int(state.global_step), loss=float(logs["loss"]))

        def on_save(self, a, state, control, **kw):
            path = os.path.join(a.output_dir, "checkpoint-%d" % state.global_step)
            emit(event="checkpoint", step=int(state.global_step), path=path)
            if os.path.exists(cfg["pauseFile"]):
                self.paused = True
                control.should_training_stop = True

    control = Control()
    trainer = SFTTrainer(
        model=model,
        tokenizer=tokenizer,
        train_dataset=dataset,
        callbacks=[control],
        args=SFTConfig(
            output_dir=cfg["checkpoints"],
            per_device_train_batch_size=cfg["bsz"],
            gradient_accumulation_steps=cfg["ga"],
            num_train_epochs=cfg["epochs"],
            max_steps=cfg.get("maxSteps", -1),
            learning_rate=cfg["lr"],
            lr_scheduler_type="cosine",
            warmup_ratio=0.03,
            logging_steps=1,
            save_strategy="steps",
            save_steps=cfg["checkpointEvery"],
            save_total_limit=3,
            optim="adamw_8bit",
            dataset_text_field="text",
            max_seq_length=cfg["seqlen"],
            report_to="none",
            seed=3407,
        ),
    )
    trainer = train_on_responses_only(trainer, instruction_part=cfg["instructionPart"], response_part=cfg["responsePart"])
    trainer.train(resume_from_checkpoint=args.resume)
    if control.paused:
        sys.exit(EXIT_PAUSED)

    adapter = os.path.join(cfg["out"], "adapter")
    model.save_pretrained(adapter)
    tokenizer.save_pretrained(adapter)
    gguf_dir = os.path.join(cfg["out"], "gguf")
    model.save_pretrained_gguf(gguf_dir, tokenizer, quantization_method=cfg["export"])
    files = sorted(glob.glob(os.path.join(gguf_dir, "*.gguf")) + glob.glob(os.path.join(gguf_dir + "_gguf", "*.gguf")))
    if not files:
        raise RuntimeError("the GGUF export made no file (it needs a C compiler and cmake)")
    emit(event="done", gguf=files[0], adapter=adapter)


if __name__ == "__main__":
    try:
        main()
    except SystemExit:
        raise
    except Exception as e:  # the message is what the page shows
        emit(event="error", message="%s: %s" % (type(e).__name__, e))
        sys.exit(1)
