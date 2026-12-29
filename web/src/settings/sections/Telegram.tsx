// Telegram (bots.md section 7): the bot and its pairing. Talk to KAgent from a phone, and get alerts, approvals
// and automation results there. The daemon only makes an outbound connection to
// Telegram; the bot token stays in the daemon, and this page only hears whether there
// is one.
import { useState, type FormEvent } from "react";
import type { SectionProps } from "../registry";
import { WARNING } from "../telegram/warning";
import { Badge, Field, GroupCard, Row, SectionPage, Toggle, type BadgeTone } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import CardState from "../form/CardState";
import { telegramApi, type TelegramStatus } from "../telegram/api";
import { reason, useTelegram } from "../telegram/useTelegram";
import "../telegram/telegram.css";

/** The badge of the status card for the state of the bot. */
function stateOf(status: TelegramStatus | null): { tone: BadgeTone; text: string } {
  if (!status) return { tone: "neutral", text: "No answer from the daemon" };
  switch (status.status) {
    case "off":
      return { tone: "neutral", text: "Not configured" };
    case "disabled":
      return { tone: "neutral", text: "Off" };
    case "unpaired":
      return { tone: "warn", text: "Waiting for pairing" };
    case "polling":
      return { tone: "ok", text: "Connected" };
    default:
      return { tone: "bad", text: "Error" };
  }
}

function when(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}

/** When a pairing code stops being good, in words. */
function expiry(iso: string): string {
  const minutes = Math.ceil((new Date(iso).getTime() - Date.now()) / 60000);
  if (minutes <= 0) return "expired; ask for a new code";
  return `valid for ${minutes} minute${minutes === 1 ? "" : "s"}, until ${when(iso)}`;
}

const bot = (name: string | null | undefined) => (name ? `@${name}` : "the bot");

export default function TelegramSection({ title, description }: SectionProps) {
  const { report, busy } = useSettingPatch();
  const { settings, telegram, load, status, save } = useTelegram();
  const [token, setToken] = useState("");
  const [working, setWorking] = useState(false);
  const state = stateOf(status);
  const on = telegram.enabled === true;
  const configured = status?.configured === true;
  const paired = status?.paired === true;
  const name = status?.botUsername ?? null;
  const code = status?.pendingCode;
  const strangers = status?.strangers?.count ?? 0;

  /** One action of the page: its result goes to the header, a failure too. */
  const act = async (what: string, run: () => Promise<void>) => {
    setWorking(true);
    try {
      await run();
    } catch (e) {
      report(`${what} failed: ${reason(e)}`, true);
    } finally {
      setWorking(false);
    }
  };
  const refresh = async () => load.reload();
  const showCode = async () => {
    await telegramApi.pairingCode();
    await refresh();
    report("Pairing code shown. Send it to the bot from your phone.");
  };
  const unpair = async () => {
    await telegramApi.unpair();
    await refresh();
    report("Unpaired. The chat is forgotten.");
  };
  const testMessage = async () => {
    const result = await telegramApi.test();
    if (!result.ok) throw new Error(result.error ?? "Telegram did not take it");
    report("Sent. Look at the Telegram chat.");
  };
  const deleteToken = async () => {
    await telegramApi.deleteToken();
    await refresh();
    report("Token deleted. The chat is forgotten.");
  };
  const saveToken = (e: FormEvent) => {
    e.preventDefault();
    const value = token.trim();
    if (!value) return;
    void act("Saving the token", async () => {
      const saved = await telegramApi.setToken(value);
      setToken("");
      await refresh();
      report(`Saved. The bot is @${saved.botUsername}.`);
    });
  };
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Telegram bot" description="KAgent opens no port for this: the bot connects to Telegram and asks for messages.">
        <Row label="Telegram bot" hint="Telegram's servers see every message exchanged.">
          <Toggle title="Telegram bot" checked={on} disabled={!settings} onChange={(checked) => void save({ enabled: checked })} />
        </Row>
        <CardState load={load}>
          <div className="tg-status" data-status={status?.status ?? "none"}>
            <div className="tg-line">
              <Badge tone={state.tone}>{state.text}</Badge>
              {name && <span className="tg-name">@{name}</span>}
              {paired && status.chatId !== null && <span className="hint">Chat {status.chatId}, paired since {when(status.pairedAt ?? "")}</span>}
            </div>
            {paired && status.owner && (
              <p className="hint" data-fact="owner">
                The owner is {status.owner.firstName || "an account without a name"} (user id {status.owner.userId}). Only that account is served.
              </p>
            )}
            <p className="hint" data-fact="strangers" data-count={strangers}>
              {strangers === 0 ? "No messages from strangers so far." : `${strangers} message${strangers === 1 ? "" : "s"} from strangers ignored${status?.strangers?.lastAttempt ? `, last attempt ${when(status.strangers.lastAttempt)}` : ""}.`}
            </p>
            {status?.status === "error" && <p className="hint tg-bad">{status.lastError ?? "The last poll failed."}</p>}
            {status?.status === "polling" && status.lastError && <p className="hint">Last error, since recovered: {status.lastError}</p>}
            {status?.status === "unpaired" && <p className="hint">Ask for a pairing code, then send it as /start &lt;code&gt; to {bot(name)} from the Telegram chat that should talk to KAgent.</p>}
            {status?.status === "disabled" && <p className="hint">Switched off. Turn the Telegram bot on to pair a chat.</p>}
            {status?.status === "off" && <p className="hint">Not configured yet: paste the token of a bot you made with @BotFather.</p>}
            {status?.pairingLockedUntil && (
              <p className="hint" role="alert">
                Five wrong pairing codes were sent: pairing is locked until {new Date(status.pairingLockedUntil).toLocaleTimeString()}. The code below is new.
              </p>
            )}
            {code && (
              <p className="tg-code">
                <span className="tg-code-digits">{code.code}</span>
                <span className="hint">Pairing code, {expiry(code.expiresAt)}.</span>
                <span className="hint">
                  Send <code>/start {code.code}</code> to {bot(name)}.
                </span>
              </p>
            )}
            <div className="row">
              <button type="button" disabled={working || !configured || !on || paired} onClick={() => void act("Pairing code", showCode)}>
                Show pairing code
              </button>
              {paired && (
                <button type="button" disabled={working} onClick={() => void act("Unpairing", unpair)}>
                  Unpair
                </button>
              )}
              <button type="button" disabled={working || !paired || !on} onClick={() => void act("Test message", testMessage)}>
                Send test message
              </button>
              {configured && (
                <button type="button" className="danger" disabled={working} onClick={() => void act("Deleting the token", deleteToken)}>
                  Delete token
                </button>
              )}
            </div>
          </div>
        </CardState>
        <form className="ui-form" onSubmit={saveToken}>
          <Field label="Bot token" hint="From @BotFather in Telegram. It stays in the daemon and your desktop keyring; this page only hears whether there is one.">
            <input type="password" value={token} autoComplete="off" spellCheck={false} placeholder={configured ? "A token is saved; paste another to replace it" : "123456789:AA..."} onChange={(e) => setToken(e.target.value)} />
          </Field>
          <div className="row">
            <button className="primary" type="submit" disabled={working || busy || token.trim() === ""}>
              Save token
            </button>
          </div>
        </form>
        <p className="hint ui-note">{WARNING}</p>
      </GroupCard>
    </SectionPage>
  );
}
