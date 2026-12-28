// Telegram -> Voice notes (bots.md section 3.1).
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import NotReady from "../telegram/NotReady";
import VoiceCard from "../telegram/VoiceCard";
import { useTelegram } from "../telegram/useTelegram";
import "../telegram/telegram.css";

export default function TelegramVoice({ title, description }: SectionProps) {
  const { settings, load, save } = useTelegram();
  return (
    <SectionPage title={title} description={description}>
      <NotReady load={load} />
      <VoiceCard settings={settings} onReplies={(voiceReplies) => void save({ voiceReplies })} />
    </SectionPage>
  );
}
