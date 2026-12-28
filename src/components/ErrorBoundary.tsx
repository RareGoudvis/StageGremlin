// If one screen or dialog crashes while drawing, only that part is replaced by a message.
// Without this React blanks the whole window, in the middle of a show. The sound is not affected:
// it plays in the engine, and Stop all / Panic are handled outside the screens.

import { Component, type ReactNode } from "react";
import { tr } from "../i18n";

interface Props {
  children: ReactNode;
  /** For a dialog: "Close" puts it away. Without it: "Show it again" retries. */
  onClose?: () => void;
}

export class ErrorBoundary extends Component<Props, { error: string | null }> {
  state = { error: null as string | null };

  static getDerivedStateFromError(e: unknown) {
    return { error: String(e) };
  }

  componentDidCatch(e: unknown) {
    console.error("[cueplay] a screen crashed", e);
  }

  render() {
    if (this.state.error === null) return this.props.children;
    const again = () => {
      this.props.onClose?.();
      this.setState({ error: null });
    };
    const box = (
      <div role="alert" className="dialog" style={{ maxWidth: 560, margin: "auto", borderColor: "var(--red)" }}>
        <span className="cond" style={{ fontSize: 24, fontWeight: 800 }}>{tr("m.crash.title")}</span>
        <span style={{ fontSize: 15, color: "var(--dim)", lineHeight: 1.4 }}>{tr("m.crash.body")}</span>
        <span className="mono" style={{ fontSize: 12, color: "var(--mute)", wordBreak: "break-word", userSelect: "text" }}>{this.state.error}</span>
        <button className="b btn btn-go" onClick={again} style={{ height: 40, alignSelf: "flex-end" }}>{tr(this.props.onClose ? "m.crash.close" : "m.crash.again")}</button>
      </div>
    );
    return this.props.onClose ? <div className="scrim">{box}</div> : box;
  }
}
