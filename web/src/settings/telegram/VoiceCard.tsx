// The Voice card of Settings -> Telegram (bots.md section 3.1, T2): which speech providers read a voice note and make the reply, when an
// answer also comes back as a voice note, the limits, and where the audio goes. The providers themselves are set on the Speech card.
import type { Settings } from "../../api";
import { GroupCard, Row } from "../ui";
import Select from "../Select";

type Replies = "whenSpoken" | "always" | "never";

/** The line for one provider: its name and where it is set, or that none is. */
function providerLine(kind: "stt" | "tts", id: string | undefined): string {
  if (id) return `${kind === "stt" ? "Speech to text" : "Text to speech"}: ${id}.`;
  return kind === "stt" ? "No speech-to-text provider set: voice notes are not read." : "No text-to-speech provider set: answers stay text.";
}

export default function VoiceCard({ settings, onReplies }: { settings: Settings | undefined; onReplies: (value: Replies) => void }) {
  const stt = settings?.voice?.sttProvider || undefined;
  const tts = settings?.voice?.ttsProvider || undefined;
  const replies = settings?.telegram?.voiceReplies ?? "whenSpoken";
  return (
    <GroupCard title="Voice" description="Voice notes and audio files you send are read by the speech-to-text provider; an answer can come back as a voice note, with its text.">
      <Row label="Providers" hint="Chosen on the Speech card of the Voice page, the same ones as in a voice session.">
        <div className="tg-voice" data-fact="voice-providers">
          <p data-fact="stt" data-set={stt ? "yes" : "no"}>{providerLine("stt", stt)}</p>
          <p data-fact="tts" data-set={tts ? "yes" : "no"}>{providerLine("tts", tts)}</p>
          <a href="#view=settings&section=voice">Open the Speech card</a>
        </div>
      </Row>
      <Row label="Voice replies" hint="When an answer also comes back as a voice note. The text is always sent first and in full; cards, alerts and run messages stay text.">
        <Select aria-label="Voice replies" value={replies} disabled={!settings} onChange={(e) => onReplies(e.target.value as Replies)}>
          <option value="whenSpoken">When I speak</option>
          <option value="always">Always</option>
          <option value="never">Never</option>
        </Select>
      </Row>
      <Row label="Limits" hint="Up to 20 MB and 5 minutes a clip. Taken as they are: Ogg or Opus, MP3, M4A, FLAC, WAV, WebM. Nothing is converted.">
        <span data-fact="voice-limits">20 MB, 5 minutes</span>
      </Row>
      <p className="hint ui-note" data-fact="voice-privacy">
        The audio of a voice note goes to {stt ? `the speech-to-text provider (${stt})` : "the speech-to-text provider you set"}, and the text of an answer to {tts ? `the text-to-speech provider (${tts})` : "the text-to-speech provider you set"}. Telegram's servers hold the notes too.
      </p>
    </GroupCard>
  );
}
