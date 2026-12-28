// On the sub-pages of Telegram: without a bot token or a paired chat, say so and point to the page that sets them.
import CardState from "../form/CardState";
import LinkRow from "../parts/LinkRow";
import type { useTelegram } from "./useTelegram";

export default function NotReady({ load }: { load: ReturnType<typeof useTelegram>["load"] }) {
  const status = load.data;
  return (
    <CardState load={load}>
      {status && !(status.configured && status.paired) && (
        <LinkRow text={status.configured ? "No chat is paired with the bot yet." : "The bot has no token yet."} linkLabel="Open Telegram" section="telegram" />
      )}
    </CardState>
  );
}
