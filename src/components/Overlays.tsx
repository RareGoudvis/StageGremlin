// The confirm dialog and the toast, drawn on top of every screen.

import { useEffect, useRef } from "react";
import { useUi, type Answer } from "../uiStore";
import { translate } from "../i18n";
import { useSettings } from "../settingsStore";

export function ConfirmDialog() {
  const req = useUi((s) => s.confirm);
  const answer = useUi((s) => s.answer);
  const okRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!req) return;
    okRef.current?.focus();
    // Enter confirms, Esc cancels. Capture phase so Run's own keys (Space = GO) don't fire underneath.
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopImmediatePropagation(); answer("cancel"); }
      else if (e.key === "Enter") {
        e.preventDefault();
        e.stopImmediatePropagation();
        // After Tab, Enter means the button that has the focus.
        const b = document.activeElement as HTMLElement | null;
        answer((b?.dataset.answer as Answer | undefined) ?? "confirm");
      }
      else if (e.key === " ") { e.preventDefault(); e.stopImmediatePropagation(); }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [req, answer]);

  if (!req) return null;
  return (
    <div className="scrim" onPointerDown={(e) => e.target === e.currentTarget && answer("cancel")}>
      <div role="alertdialog" aria-label={req.title} className="dialog" style={{ borderColor: req.danger ? "var(--red)" : "var(--line)" }}>
        <span className="cond" style={{ fontSize: 24, fontWeight: 800 }}>{req.title}</span>
        <span style={{ fontSize: 15, color: "var(--dim)", lineHeight: 1.4, whiteSpace: "pre-line" }}>{req.body}</span>
        <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
          {req.otherLabel && (
            <button className="b btn" data-answer="other" onClick={() => answer("other")} style={{ height: 40, marginRight: "auto", color: "var(--redtx)" }}>{req.otherLabel}</button>
          )}
          {req.cancelLabel !== null && (
            <button className="b btn" data-answer="cancel" onClick={() => answer("cancel")} style={{ height: 40 }}>{req.cancelLabel ?? translate(useSettings.getState().ui.lang, "cancel")}</button>
          )}
          <button
            ref={okRef}
            className="b btn"
            data-answer="confirm"
            onClick={() => answer("confirm")}
            style={{ height: 40, fontWeight: 800, background: req.danger ? "var(--red)" : "var(--gobg)", color: req.danger ? "var(--onred)" : "var(--ongo)" }}
          >
            {req.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

export function Toast() {
  const t = useUi((s) => s.toast);
  if (!t) return null;
  return <div role="status" className="toast">{t.text}</div>;
}
