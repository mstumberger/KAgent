// Telegram -> What is sent (bots.md section 7): run progress, alerts, the morning report, approvals and the unanswered line.
import type { SectionProps } from "../registry";
import { Field, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import NotReady from "../telegram/NotReady";
import { useTelegram } from "../telegram/useTelegram";
import "../telegram/telegram.css";

const DEFAULT_DELAY = 20;
const DEFAULT_UNANSWERED = 15;
/** The line about remote control (bots.md section 7). */
const WARNING = "Only your own Telegram account, in its private chat with the bot, can talk to KAgent: a message from anyone else, a group or a channel gets no answer. What you write there can ask KAgent to do things; anything that always asks, or can destroy something, asks again in the chat. In @BotFather turn off Allow Groups and Inline Mode for this bot.";

export default function TelegramNotices({ title, description }: SectionProps) {
  const { save: saveSection } = useSettingPatch();
  const { settings, telegram, load, status, save } = useTelegram();
  const paired = status?.paired === true;
  const [delay, setDelay, delayDirty] = useDraft(telegram.approvalForwardSec ?? DEFAULT_DELAY);
  const delayOk = Number.isInteger(delay) && delay >= 5 && delay <= 600;
  const [minutes, setMinutes, minutesDirty] = useDraft(telegram.unansweredAfterMin ?? DEFAULT_UNANSWERED);
  const minutesOk = Number.isInteger(minutes) && minutes >= 1 && minutes <= 1440;
  const saveDelay = () => {
    if (delayDirty && delayOk) void save({ approvalForwardSec: delay });
  };
  const saveMinutes = () => {
    if (minutesDirty && minutesOk) void save({ unansweredAfterMin: minutes });
  };

  return (
    <SectionPage title={title} description={description}>
      <NotReady load={load} />
      <GroupCard title="What goes to the chat" description="Run progress, alerts, the morning report, approvals and the results of automations, each while the bot is on and a chat is paired.">
        <Row label="Run progress" hint="A run you start in the chat is always followed there. Turn this on to follow runs started on the board or by the Brain too.">
          <Toggle title="Run progress" checked={telegram.notifyRuns !== false} disabled={!settings} onChange={(checked) => void save({ notifyRuns: checked })} />
        </Row>
        <Row label="Pin the live message" hint="While a run goes, its live message is pinned in the chat without a sound, and unpinned when the run ends. Only the bot's own pin is ever removed.">
          <Toggle title="Pin the live message" checked={telegram.pinRunMessage !== false} disabled={!settings} onChange={(checked) => void save({ pinRunMessage: checked })} />
        </Row>
        <Row label="Push alerts" hint="New alerts of severity review and high. Review waits for the quiet hours to end; high always goes.">
          <Toggle title="Push alerts" checked={telegram.notifyAlerts !== false} disabled={!settings} onChange={(checked) => void save({ notifyAlerts: checked })} />
        </Row>
        <Row label="Morning report" hint={paired ? "The calendar's morning report goes to the chat at its time. The same switch is on Calendar, Morning report." : "Pair the bot first."}>
          <Toggle title="Morning report" checked={paired && settings?.calendar?.report?.telegram !== false} disabled={!settings || !paired} onChange={(checked) => void saveSection("calendar", { report: { telegram: checked } })} />
        </Row>
        <Row label="Forward approvals" hint="A card nobody answers on the desktop for a while goes to the chat, with Allow once and Deny. A call your own Telegram message caused is asked in the chat at once, destructive ones with Confirm. Other destructive calls and plans are never sent.">
          <Toggle title="Forward approvals" checked={telegram.forwardApprovals === true} disabled={!settings} onChange={(checked) => void save({ forwardApprovals: checked })} />
        </Row>
        <form className="ui-form" onSubmit={(e) => void (e.preventDefault(), saveDelay())}>
          <Field label="Wait before forwarding" hint="5 to 600 seconds.">
            <input type="number" min={5} max={600} value={Number.isNaN(delay) ? "" : delay} disabled={!settings || telegram.forwardApprovals !== true} onChange={(e) => setDelay(e.target.valueAsNumber)} onBlur={saveDelay} />
          </Field>
        </form>
        <Row label="Tell me about a card nobody answered" hint="One line in the chat for a card that waits too long, saying who raised it, how long and its short id. Never what it asks for, and no buttons: you answer it in KAgent.">
          <Toggle title="Tell me about a card nobody answered" checked={telegram.notifyUnanswered === true} disabled={!settings} onChange={(checked) => void save({ notifyUnanswered: checked })} />
        </Row>
        <form className="ui-form" onSubmit={(e) => void (e.preventDefault(), saveMinutes())}>
          <Field label="Minutes before that line" hint="1 to 1440 minutes.">
            <input type="number" min={1} max={1440} value={Number.isNaN(minutes) ? "" : minutes} disabled={!settings || telegram.notifyUnanswered !== true} onChange={(e) => setMinutes(e.target.valueAsNumber)} onBlur={saveMinutes} />
          </Field>
        </form>
        <Row label="Allow root actions" hint="Root actions may be approved from the chat too. Off: their cards stay on the desktop.">
          <Toggle title="Allow root actions" checked={telegram.allowPrivileged === true} disabled={!settings} onChange={(checked) => void save({ allowPrivileged: checked })} />
        </Row>
        <p className="hint ui-note">{WARNING}</p>
      </GroupCard>
    </SectionPage>
  );
}
