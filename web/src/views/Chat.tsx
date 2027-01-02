import { loadDraft, saveDraft } from "../draft";
import Approvals from "../components/Approvals";
import DocumentPasswords from "../components/DocumentPasswords";
import SecretRequests from "../components/SecretRequests";
import RootProgress from "../components/RootProgress";
import CommandInput from "../components/CommandInput";
import ModelMenu from "../components/ModelMenu";
import ContextRing from "../components/ContextRing";
import { useChoice } from "../components/useChoice";
import { Bubble } from "../components/transcript";
import WorkPanel from "../components/WorkPanel";
import { useWide } from "../components/panes/useWide";
import PaneHandle from "../components/panes/PaneHandle";
import AgentsCard from "../components/AgentsCard";
import DiagramBlock from "../components/diagram/DiagramBlock";
import { forgottenDiagrams } from "../components/diagram/forgotten";
import { DiagramChat, useEditableChat } from "../components/diagram/editing";
import OpenTerminal from "../settings/coders/OpenTerminal";
import RunReview from "../settings/coders/RunReview";
import { agentCards, placeAgents } from "../components/agents";
import { Fragment, memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent } from "react";
import { useStick } from "../components/useStick";
import { useWindow } from "../components/useWindow";
import { useMessageJump } from "../components/useMessageJump";
import { useStreamReasoning, useStreamText } from "../stream";
import { ApiError, type Message } from "../api";
import Attachments from "../components/Attachments";
import { useComposerImages } from "../components/useComposerImages";
import { tellProviderLine, imageFiles, ACCEPT } from "../images";
import { AUDIO_TYPES, audioLine, uploadAudio } from "../artifacts";
import DocChips from "../components/DocChips";
import { useComposerDocs } from "../documents";
import { notify } from "../components/toasts";
import { cancelSession, getStore, openSession, rememberImagesNotice, sendMessage, setPlan, setView, takeComposerDraft, useStore } from "../store";
import Icon from "../components/Icon";
import UsageLine from "../components/UsageLine";
import GoalStrip from "../components/GoalStrip";
import { OutsideText } from "../components/outsideText";
import { goalCommand } from "../goalCommand";
import WaitingLine from "../components/WaitingLine";
import TurnEnd from "../components/TurnEnd";
import { endsWithAnswer } from "../components/turnAnswer";
import { useVoice } from "../voice/useVoice";
import { countRender } from "../perfCount";
import { voice } from "../voice/controller";
import ForkHost from "../components/fork/ForkHost";
import SidePanel from "../components/side/SidePanel";
import { askSide, openSide } from "../components/side/side";
import ResearchSheet from "../components/research/ResearchSheet";
import ResearchCards from "../components/research/ResearchCard";
import { openSheet } from "../components/research/research";
import { researchArg, sideArg } from "../commands";
import EditBanner from "../components/fork/EditBanner";
import ForkedLine from "../components/fork/ForkedLine";
import { askEditName, useEditing } from "../components/fork/edit";
import RunCards from "../components/flows/RunCards";
import WorkflowMenu from "../components/flows/WorkflowMenu";
import { useFlow } from "../components/flows/useFlow";

const EMPTY: never[] = [];
const NO_MESSAGES: Message[] = [];

/** Talk in this chat: opens it in voice mode and starts (or moves) voice into it. */
function talkHere(sessionId: string | null) {
  const liveVoice = (getStore().state?.settings.liveVoice as string) || undefined;
  if (voice.active && voice.sessionId === sessionId) {
    voice.stop();
    return;
  }
  setView("voice");
  if (voice.active) {
    voice.stop();
    setTimeout(() => voice.start(sessionId, liveVoice), 600);
    return;
  }
  voice.start(sessionId, liveVoice);
}

const WRITING: Message = { role: "assistant", content: "" };

/** The answer being written: the one component that hears every streamed piece. */
const StreamBubble = memo(function StreamBubble({ sessionId, onGrow }: { sessionId: string | null; onGrow: (force?: boolean) => void }) {
  countRender("StreamBubble");
  const text = useStreamText(sessionId);
  const thinking = useStreamReasoning(sessionId);
  useLayoutEffect(() => {
    onGrow();
  }, [text, thinking, onGrow]);
  if (!text) return null;
  return <Bubble m={WRITING} streaming={text} thinking={thinking || undefined} />;
});

export default function Chat() {
  const s = useStore();
  countRender("Chat");
  // Opens with the text another view left for the composer ("New skill with the agent" in Settings > Skills).
  const [text, setText] = useState(() => s.composerDraft || loadDraft());
  // The Plan toggle next to Send: armed for the next message until it is sent, and on while
  // the session plans (the chip above the composer says so, with Cancel plan).
  const [planNext, setPlanNext] = useState<{ session: string | null; on: boolean }>({ session: null, on: false });
  const [planBusy, setPlanBusy] = useState(false);
  // The model menu above the composer is open: the slash picker stays shut.
  const [menuOpen, setMenuOpen] = useState(false);
  const choice = useChoice(s.activeSession);
  // Something can answer: the default model, or the conversation's own choice (picker.md section 5.1).
  const canAnswer = !choice.none;
  // A chosen workflow or `/run` makes a line start a run (flows.md section 1).
  const flow = useFlow(s.activeSession, setText);
  const { ref: listRef, follow } = useStick<HTMLDivElement>();
  // Images of the message being written (vision.md section 1): pasted, dropped on the conversation, or attached.
  const pics = useComposerImages(s.activeSession, choice.answering, s.models, (s.state?.settings.visionModel as string | undefined) ?? "");
  // PDFs of the message being written (ocr.md section 12.8).
  const docs = useComposerDocs(s.activeSession, (t) => notify(t));
  const fileInput = useRef<HTMLInputElement>(null);
  const pdfInput = useRef<HTMLInputElement>(null);
  const audioInput = useRef<HTMLInputElement>(null);
  // Audio goes to the conversation as an artifact; the message names it so the model has its id (media.md section 4).
  const attachAudio = (files: File[]) => {
    const session = s.activeSession;
    for (const file of files.filter((f) => f.type.startsWith("audio/"))) {
      if (!session) continue;
      uploadAudio(session, file).then(
        (a) => setText((t) => `${t}${t && !t.endsWith("\n") ? "\n" : ""}${audioLine(a)}`),
        (e: unknown) => notify(e instanceof Error ? e.message : String(e)),
      );
    }
  };
  const [dropping, setDropping] = useState(false);
  const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files");
  const canSend = !pics.uploading && !docs.uploading && (text.trim().length > 0 || pics.items.length > 0 || docs.items.length > 0) && canAnswer;
  // One shared empty list: a fresh `[]` per render would defeat the memo of the cards.
  const messages = s.activeSession ? (s.messages[s.activeSession] ?? NO_MESSAGES) : NO_MESSAGES;
  const running = s.activeSession ? s.running.has(s.activeSession) : false;
  const planning = s.activeSession ? (s.planning[s.activeSession] ?? false) : false;
  // The subagents of the open session (agents.md section 6): its cards sit in the transcript
  // under the message that reports each of them.
  const children = s.activeSession ? (s.children[s.activeSession] ?? EMPTY) : EMPTY;
  const cards = useMemo(() => agentCards(children, messages, s.running), [children, messages, s.running]);
  const placed = useMemo(() => placeAgents(messages, cards), [messages, cards]);
  const forgotten = useMemo(() => forgottenDiagrams(messages, running), [messages, running]);
  // The session of a subagent opens read-only, with the way back to the one that started it.
  const info = s.activeSession ? s.metas[s.activeSession] : undefined;
  const subagent = info?.origin === "subagent";
  const parentId = s.activeSession ?? "";
  // The flows this conversation drew offer "Edit" (diagrams.md section 13.2).
  const editable = useEditableChat(s.activeSession, subagent, messages);
  // A message being edited (fork.md section 4): Send asks for the name of the new conversation instead of sending here.
  const editing = useEditing();
  const armed = !planning && planNext.on && planNext.session === s.activeSession;
  const togglePlan = async () => {
    if (planning && s.activeSession) {
      setPlanBusy(true);
      try {
        await setPlan(s.activeSession, false);
      } catch {
        // The store shows why, as a notice in the header.
      } finally {
        setPlanBusy(false);
      }
      return;
    }
    setPlanNext({ session: s.activeSession, on: !armed });
  };
  // A long conversation draws only what is near the screen (ui-performance.md section 4).
  const win = useWindow(listRef, messages.length, s.activeSession, follow);
  useMessageJump(listRef, win.active, win.jumpTo);
  const item = (m: Message, i: number) => (
    <Fragment key={i}>
      <Bubble m={m} sessionId={s.activeSession} index={subagent ? undefined : i} />
      {forgotten.get(i)?.map((id) => <DiagramBlock key={id} id={id} />)}
      {(placed.under.get(i) ?? []).map((card) => (
        <AgentsCard key={card.id} child={card} parentId={parentId} />
      ))}
    </Fragment>
  );
  const v = useVoice();
  const talking = v.active && v.sessionId === s.activeSession;
  const pendingText = v.pending.map((l) => l.text).join("|").length;

  // The end follows what is added while the owner is at the end; a message the owner just sent, or another conversation, takes them there.
  const lastSession = useRef<string | null>(null);
  useLayoutEffect(() => {
    const sessionChanged = lastSession.current !== s.activeSession;
    lastSession.current = s.activeSession;
    follow(sessionChanged || messages[messages.length - 1]?.role === "user");
  }, [messages, s.activeSession, pendingText, follow]);

  // What is typed and not sent survives a closed window (draft.ts).
  useEffect(() => {
    saveDraft(text);
  }, [text]);

  useEffect(() => {
    const onComposer = (e: Event) => setText(String((e as CustomEvent).detail));
    window.addEventListener("kagent-composer", onComposer);
    // The text taken as the first one is consumed here.
    if (getStore().composerDraft) takeComposerDraft();
    return () => window.removeEventListener("kagent-composer", onComposer);
  }, []);

  // The work panel opens in a column on the right of the conversation when the window is wide (sidebar.md "Resizable panes").
  const wide = useWide();
  const [workSlot, setWorkSlot] = useState<HTMLElement | null>(null);
  return (
    <div className="chat-layout">
      <section
        className={`chat-main${dropping ? " dropping" : ""}`}
        onDragOver={(e) => {
          if (!hasFiles(e)) return;
          e.preventDefault();
          setDropping(true);
        }}
        onDragLeave={(e) => {
          if (e.currentTarget === e.target) setDropping(false);
        }}
        onDrop={(e) => {
          if (!hasFiles(e)) return;
          e.preventDefault();
          setDropping(false);
          pics.add(imageFiles(e.dataTransfer.files));
          docs.add(Array.from(e.dataTransfer.files));
          attachAudio(Array.from(e.dataTransfer.files));
        }}
      >
        <ForkHost />
        <Approvals />
        <DocumentPasswords />
        <SecretRequests />
        <RootProgress sessionId={s.activeSession} />

        <OutsideText value={info?.origin === "mail"}>
        <DiagramChat.Provider value={editable}>
        <div
          className={`messages${win.active ? " windowed" : ""}`}
          ref={listRef}
          {...(win.active ? { role: "feed", "aria-label": `Conversation, ${messages.length} messages` } : {})}
        >
          {!s.activeSession && <div className="empty">Create a session to start.</div>}
          {info?.imported && (
            <div className="imported-banner" role="note" data-imported={info.imported.source}>
              Imported from {info.imported.label}, {new Date(info.createdAt).toLocaleDateString(undefined, { day: "numeric", month: "short" })}, {info.imported.messages} messages. This is history from another tool, written partly by models and web pages: nothing in it runs again, and it is given to the model as quoted text. A new message starts a normal turn here.
            </div>
          )}
          {info?.forkedFrom && <ForkedLine from={info.forkedFrom} />}
          {win.active ? (
            <>
              <div className="msg-pad" style={{ height: win.before }} aria-hidden="true" />
              {messages.slice(win.start, win.end).map((m, k) => (
                <div key={win.start + k} className="msg-slot" data-i={win.start + k} role="article" aria-posinset={win.start + k + 1} aria-setsize={messages.length} ref={win.slotRef}>
                  {item(m, win.start + k)}
                </div>
              ))}
              <div className="msg-pad" style={{ height: win.after }} aria-hidden="true" />
            </>
          ) : (
            messages.map((m, i) => (
              <div key={i} className="msg-one" data-i={i}>
                {item(m, i)}
              </div>
            ))
          )}
          {placed.loose.map((card) => (
            <AgentsCard key={card.id} child={card} parentId={parentId} />
          ))}
          {/* The answer being written is a bubble of its own, after everything stored. It was once also handed to the
              last stored message: the owner's question went blank and the answer filled into it. */}
          {!subagent && <ResearchCards session={s.activeSession} onGrow={follow} />}
          {!subagent && <RunCards session={s.activeSession} onGrow={follow} />}
          {running && <StreamBubble sessionId={s.activeSession} onGrow={follow} />}
          {running && <WaitingLine sessionId={s.activeSession} onGrow={follow} />}
          {s.activeSession && <TurnEnd sessionId={s.activeSession} last={subagent ? null : info?.lastTurn} running={running} answered={endsWithAnswer(messages)} />}
          {talking &&
            v.pending.map((l, i) => (
              <div key={`live-${i}`} className={`bubble ${l.who === "user" ? "user" : "assistant"} live`}>
                <span className="via">voice, live</span>
                <div className="content">{l.text}</div>
              </div>
            ))}
        </div>
        </DiagramChat.Provider>
        </OutsideText>

        <WorkPanel sessionId={s.activeSession} slot={wide ? workSlot : null} />

        {subagent ? (
          <>
          {info.coder?.review && <RunReview review={info.coder.review} />}
          <div className="agent-readonly" role="note">
            <span>
              Read-only: this is the session of the {info.coder ? <>coding agent ({info.coder.tool}, profile {info.coder.profile})</> : "subagent"} <strong>{info.title}</strong>. Its answer arrives in the session that started it.
              {info.coder?.resume && <> It resumes the conversation {info.coder.resume.slice(0, 8)}.</>}
            </span>
            {info.coder?.sessionId && <OpenTerminal tool={info.coder.tool} sessionId={info.coder.sessionId} disabled={running} reason="The run is still working" />}
            {info.parent && (
              <button type="button" onClick={() => void openSession(info.parent as string)}>
                Back to the main session
              </button>
            )}
          </div>
          </>
        ) : (
        <>
        <SidePanel session={s.activeSession} onMove={(q) => setText((t) => (t.trim() ? `${t}\n${q}` : q))} />
        <ResearchSheet session={s.activeSession} />
        <UsageLine sessionId={s.activeSession} />
        <GoalStrip sessionId={s.activeSession} />
        <form
          className="composer"
          onSubmit={(e) => {
            e.preventDefault();
            if (!canSend) return;
            if (text.trim() === "/plan" && pics.items.length === 0 && docs.items.length === 0) {
              // The command alone: the next message starts in plan mode.
              setPlanNext({ session: s.activeSession, on: true });
              setText("");
              return;
            }
            // A side question is no message: the attachments, an edit and the Plan toggle stay as they are (side-question.md).
            const side = sideArg(text);
            if (side !== null && s.activeSession) {
              if (!side) openSide(s.activeSession);
              else if (!askSide(s.activeSession, side)) return notify("A side question is being answered: stop it or wait.");
              setText("");
              return;
            }
            // A research is no message: the attachments, an edit and the Plan toggle stay as they are (research.md).
            const research = researchArg(text);
            if (research !== null && s.activeSession) {
              openSheet(s.activeSession, research);
              setText("");
              return;
            }
            // A goal is no message (session-goal.md section 14).
            if (s.activeSession && goalCommand(s.activeSession, text)) return setText("");
            if (editing && editing.session === s.activeSession) {
              // The images and PDFs of the composer belong to this conversation: they cannot go with an edit.
              if (pics.items.length > 0 || docs.items.length > 0) notify("An edit sends text only: remove the attachments first.");
              else askEditName(editing.session, editing.index, text);
              return;
            }
            if (flow.take(text, pics.items.length > 0 || docs.items.length > 0)) return;
            const sentText = text;
            const sentImages = pics.items;
            const sentDocs = docs.items;
            if (pics.providerLine && s.activeSession) {
              tellProviderLine(s.activeSession);
              void rememberImagesNotice(s.activeSession);
            }
            // A message that was not accepted comes back to the composer with its images.
            sendMessage(sentText, armed, sentImages.map((a) => a.ref?.id ?? ""), sentDocs.map((d) => d.id ?? "")).catch((err) => {
              setText(sentText);
              pics.restore(sentImages);
              docs.restore(sentDocs);
              // A refused turn has its notice already (vision.md section 2).
              if (!(err instanceof ApiError && err.code === "refused")) notify(err instanceof Error ? err.message : String(err));
            });
            setText("");
            pics.clear();
            docs.clear();
            setPlanNext({ session: null, on: false });
          }}
        >
          <EditBanner sessionId={s.activeSession} onCancel={() => setText("")} />
          <Attachments items={pics.items} onRemove={pics.remove} providerLine={pics.providerLine} />
          <DocChips items={docs.items} onRemove={docs.remove} />
          <CommandInput
            value={text}
            onImages={pics.add}
            onDocs={docs.add}
            skills={s.skills}
            suspend={menuOpen}
            onChange={setText}
            onPick={setText}
            placeholder={talking ? "Listening... you can also type" : !canAnswer ? "Pick a model in the menu below first" : flow.chosen ? `This message will start a run of ${flow.chosen}` : "Ask about this machine... ( / for skills )"}
          />
          <div className="composer-bar">
            <ModelMenu sessionId={s.activeSession} onOpenChange={setMenuOpen} />
            <div className="composer-tools">
              <ContextRing sessionId={s.activeSession} running={running} />
              <input ref={fileInput} type="file" accept={ACCEPT} multiple hidden aria-label="Attach images" onChange={(e) => { pics.add(Array.from(e.target.files ?? [])); e.target.value = ""; }} />
              <input ref={audioInput} type="file" accept={AUDIO_TYPES.join(",")} multiple hidden aria-label="Attach audio files" onChange={(e) => { attachAudio(Array.from(e.target.files ?? [])); e.target.value = ""; }} />
              <button type="button" className="pics-btn" title="Attach an image" aria-label="Attach an image" disabled={!s.activeSession} onClick={() => fileInput.current?.click()}>
                <Icon name="paperclip" size={16} />
              </button>
              <input ref={pdfInput} type="file" accept="application/pdf" multiple hidden aria-label="Attach PDFs" onChange={(e) => { docs.add(Array.from(e.target.files ?? [])); e.target.value = ""; }} />
              <button type="button" className="pics-btn" title="Attach a PDF" aria-label="Attach a PDF" disabled={!s.activeSession} onClick={() => pdfInput.current?.click()}>
                <Icon name="file" size={16} />
              </button>
              <button type="button" className="pics-btn" title="Attach an audio file" aria-label="Attach an audio file" disabled={!s.activeSession} onClick={() => audioInput.current?.click()}>
                <Icon name="volume" size={16} />
              </button>
              <button
                type="button"
                className={`mic-btn${talking ? " on" : ""}${talking && v.muted ? " muted" : ""}`}
                title={talking ? "Stop talking" : "Talk in this chat"}
                aria-label={talking ? "Stop talking" : "Talk in this chat"}
                disabled={!s.activeSession || !s.state?.settings.liveModel}
                onClick={() => talkHere(s.activeSession)}
              >
                <Icon name={talking ? "stop" : "mic"} size={16} />
              </button>
              <button
                type="button"
                className={`plan-toggle${planning || armed ? " on" : ""}`}
                aria-pressed={planning || armed}
                title={planning ? "Plan mode is on: click to cancel the plan" : armed ? "The next message starts in plan mode" : "Plan first: the agent researches and shows a plan before anything changes"}
                disabled={planBusy || !s.activeSession}
                onClick={() => void togglePlan()}
              >
                Plan
              </button>
              <WorkflowMenu sessionId={s.activeSession} />
              {running ? (
                <button type="button" className="danger" onClick={() => void cancelSession()}>
                  Stop
                </button>
              ) : (
                <button className="primary" disabled={!canSend}>
                  Send
                </button>
              )}
            </div>
          </div>
        </form>
        {flow.refusal && <div className="wf-refusal wf-under" role="alert">{flow.refusal}</div>}
        </>
        )}
      </section>
      {wide && (
        <>
          <PaneHandle name="work" cssVar="--work-w" def={340} min={280} edge="left" label="Width of the work column" />
          <aside className="chat-work" aria-label="Work" ref={setWorkSlot} />
        </>
      )}
    </div>
  );
}
