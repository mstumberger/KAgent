// The frame of one item of a page, `/settings/<page>/<item>` (ui-settings.md section 4): a settings page
// with "Back to ..." above its title.
import type { ReactNode } from "react";
import Icon from "../../components/Icon";
import { SectionPage } from "../ui";
import "./parts.css";

export interface DetailPageProps {
  back: { label: string; onBack: () => void };
  title: ReactNode;
  /** The item's state beside the title (a badge, a switch). */
  state?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}

export default function DetailPage({ back, title, state, actions, children }: DetailPageProps) {
  return (
    <SectionPage
      above={
        <button type="button" className="ui-back" onClick={back.onBack}>
          <Icon name="back" size={13} />
          Back to {back.label}
        </button>
      }
      title={title}
      state={state}
      actions={actions}
    >
      {children}
    </SectionPage>
  );
}
