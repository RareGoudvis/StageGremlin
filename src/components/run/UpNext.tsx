// Scrollable "up next" list under the now-playing card: the cue standing by and
// everything after it. Each row can Skip to (move the playhead) or Make next (move the cue).
// Above it, folded: the cues already played, so a GO pressed too early can be put right
// (Skip to goes back to it; Make next plays it once more, then the show carries on).

import { useEffect, useRef, useState } from "react";
import { useDoc } from "../../store";
import type { Cue } from "../../types";
import { goQueue, trimmedLen } from "../../types";
import { fmtTime } from "../../lib/format";
import { cueRunLen } from "../../lib/showMath";
import { goFrom, makeNext, skipTo } from "../../lib/runActions";
import { useEngine } from "../../engineStore";
import { useUi } from "../../uiStore";
import { previewToggle, usePreview, usePreviewInHall } from "../../lib/preview";
import { Search } from "../Icons";
import { openMenu } from "../ContextMenu";
import { upNextMenu } from "../../lib/menus";
import { useT } from "../../i18n";

/** The GO cues before the standby cue (all of them at the end of the show). */
export function playedCues(queue: Cue[], playhead: string | null): Cue[] {
  const i = playhead ? queue.findIndex((c) => c.id === playhead) : queue.length;
  return queue.slice(0, i < 0 ? queue.length : i);
}

/** The cues the list shows, filtered by the search text. Shared with RunView's ↑/↓ keys. */
export function upNextCues(queue: Cue[], playhead: string | null, query: string): Cue[] {
  const start = playhead ? queue.findIndex((c) => c.id === playhead) : queue.length;
  const rest = queue.slice(start < 0 ? queue.length : start);
  const q = query.trim().toLowerCase();
  if (!q) return rest;
  return rest.filter((c) => `${c.number} ${c.name} ${c.notes.sound} ${c.notes.lx} ${c.notes.stage}`.toLowerCase().includes(q));
}

export function UpNext({ playhead, selectedId, onSelect, search, setSearch, searchOpen, closeSearch }: {
  playhead: string | null;
  selectedId: string | null;
  onSelect: (id: string) => void;
  search: string;
  setSearch: (v: string) => void;
  searchOpen: boolean;
  closeSearch: () => void;
}) {
  const show = useDoc((s) => s.show);
  const t = useT();
  const queue = goQueue(show);
  const rows = upNextCues(queue, playhead, search);
  const played = search ? [] : playedCues(queue, playhead);
  const [showPlayed, setShowPlayed] = useState(false);
  // Played cues first (when unfolded), then standby and the rest. `isPlayed` dims a row.
  const items = [...(showPlayed ? played.map((c) => ({ c, isPlayed: true })) : []), ...rows.map((c) => ({ c, isPlayed: false }))];
  const total = upNextCues(queue, playhead, "").reduce((a, c) => a + cueRunLen(c), 0);
  const sectionOf = new Map(show.sections.flatMap((s) => s.cues.map((c) => [c.id, s.name] as const)));
  const childrenOf = (id: string) => show.sections.flatMap((s) => s.cues).filter((c) => c.attach?.to === id);
  const rehearsal = useEngine((s) => s.rehearsal);
  const measured = useEngine((s) => s.measured);
  const previewId = usePreview((s) => (s.state?.playing ? s.cueId : null));
  const inHall = usePreviewInHall();
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  // A new cue stands by: bring the standby row back to the top of the list.
  useEffect(() => {
    const row = playhead && listRef.current?.querySelector(`[data-upnext="${playhead}"]`);
    if (row) row.scrollIntoView({ block: "start" });
    else if (listRef.current) listRef.current.scrollTop = 0;
  }, [playhead]);
  // Unfolding "Already played": show them (they sit above the standby row).
  useEffect(() => {
    if (showPlayed && listRef.current) listRef.current.scrollTop = 0;
  }, [showPlayed]);

  useEffect(() => {
    if (searchOpen) searchRef.current?.focus();
  }, [searchOpen]);
  useEffect(() => {
    if (selectedId) document.querySelector(`[data-upnext="${selectedId}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selectedId]);

  let lastSection: string | undefined;
  return (
    <section aria-label={t("run.upNext")} style={{ flex: 1, minHeight: 0, display: "flex", flexDirection: "column", borderRadius: 14, border: "1px solid var(--line)", background: "var(--p1)" }}>
      <div style={{ display: "flex", alignItems: "center", gap: 10, padding: "8px 10px 8px 14px", borderBottom: "1px solid var(--line)", minHeight: 50 }}>
        <span className="k" style={{ color: "var(--text)" }}>{t("run.upNext")} · {rows.length}</span>
        {inHall && <span className="tag tag-red" title={t("r.next.sameDevice")}>{t("r.previewInHall")}</span>}
        <span className="mono" style={{ fontSize: 14, color: "var(--dim)" }}>{t("r.next.toGo", { t: fmtTime(total) })}</span>
        <span style={{ flex: 1 }} />
        {searchOpen ? (
          <label style={{ display: "flex", alignItems: "center", gap: 6, background: "var(--p2)", borderRadius: 8, padding: "0 10px", height: 34, width: 260, outline: "2px solid var(--acc)", color: "var(--dim)" }}>
            <Search />
            <input
              ref={searchRef}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("r.next.findPh")}
              aria-label={t("r.find")}
              onKeyDown={(e) => {
                if (e.key === "Enter" && rows[0]) { onSelect(rows[0].id); closeSearch(); }
              }}
              style={{ border: 0, background: "transparent", color: "var(--text)", font: "inherit", fontSize: 14, width: "100%", outline: "none", userSelect: "text" }}
            />
          </label>
        ) : (
          <span className="mono" style={{ fontSize: 11.5, color: "var(--mute)", display: "flex", alignItems: "center", gap: 6 }}><Search /> Ctrl+K · ↑/↓</span>
        )}
      </div>
      <div ref={listRef} className="scroll upnext-list" style={{ flex: 1, minHeight: 0, padding: 6 }}>
        {played.length > 0 && (
          <button className="b" tabIndex={-1} aria-expanded={showPlayed} onClick={() => setShowPlayed(!showPlayed)} title={t("r.next.playedHint")}
            style={{ width: "100%", display: "flex", alignItems: "center", gap: 8, padding: "8px 10px", borderRadius: 10, background: "transparent", color: "var(--dim)", fontSize: 13, fontWeight: 700, textAlign: "left" }}>
            <span style={{ width: 14 }}>{showPlayed ? "▾" : "▸"}</span>
            {t("r.next.played", { n: played.length })}
            <span style={{ fontWeight: 400, color: "var(--mute)" }}>· {t("r.next.playedHint")}</span>
          </button>
        )}
        {items.map(({ c, isPlayed }, idx) => {
          const i = idx - (showPlayed ? played.length : 0);
          const sec = sectionOf.get(c.id);
          const header = sec !== lastSection ? sec : undefined;
          lastSection = sec;
          const standby = c.id === playhead;
          const selected = c.id === selectedId;
          const kids = childrenOf(c.id);
          const len = trimmedLen(c);
          return (
            <div key={c.id}>
              {header && <div className="cond" style={{ fontSize: 12, fontWeight: 800, letterSpacing: ".12em", color: "var(--acc)", padding: "10px 10px 4px", textTransform: "uppercase" }}>{header}</div>}
              <div
                data-upnext={c.id}
                className="upnext"
                // Its buttons show on the row you point at or picked, on standby, and while it previews (styles.css).
                data-standby={standby || undefined}
                data-on={standby || selected || previewId === c.id || undefined}
                onClick={() => onSelect(c.id)}
                onContextMenu={(e) => { onSelect(c.id); openMenu(e, upNextMenu(c, playhead)); }}
                style={{
                  display: "flex", alignItems: "center", gap: 10, padding: "8px 10px", borderRadius: 10, opacity: isPlayed ? 0.6 : 1,
                  background: standby ? "var(--p2)" : selected ? "var(--p2)" : "transparent",
                  boxShadow: standby ? "inset 0 0 0 1px var(--acc)" : selected ? "inset 0 0 0 1px var(--hl)" : "none",
                }}
              >
                <span className="upnext-state k" style={{ width: 62, flex: "none", color: standby ? "var(--acc)" : undefined }}>{standby ? t("run.standby") : isPlayed ? t("r.next.playedTag") : i === 1 && !search ? t("run.then") : ""}</span>
                <span className="upnext-no mono" style={{ fontSize: 19, fontWeight: 600, width: 44 }}>{c.number}</span>
                <span style={{ width: 4, alignSelf: "stretch", borderRadius: 2, background: c.color ?? "var(--line)" }} />
                <span style={{ display: "flex", flexDirection: "column", flex: 1, minWidth: 0, gap: 1 }}>
                  <span className="clamp1 upnext-name" style={{ fontSize: 19, fontWeight: 700 }}>{c.name}</span>
                  <span className="clamp1" style={{ fontSize: 15.5, color: c.notes.sound ? "var(--ambtx)" : "var(--mute)" }}>
                    {c.notes.sound || "—"}{kids.length ? t("r.next.fires", { list: kids.map((k) => k.number).join(", ") }) : ""}
                  </span>
                  {c.notes.lx && <span className="clamp1" style={{ fontSize: 14.5, color: "var(--lx)" }}>LX · {c.notes.lx}</span>}
                  {rehearsal && (
                    <span style={{ display: "flex", gap: 4, flexWrap: "wrap", marginTop: 3 }}>
                      <span className="k" style={{ fontSize: 9.5, alignSelf: "center" }}>{t("r.next.startFrom")}</span>
                      {[{ t: c.trimIn, label: t("r.next.start") }, ...c.markers].map((m) => (
                        <button key={m.label + m.t} className="b btn" tabIndex={-1} onClick={(e) => { e.stopPropagation(); goFrom(c.id, m.t); }}
                          style={{ height: 24, fontSize: 11.5, padding: "0 8px", background: "var(--ambbg)", color: "var(--ambtx)", fontWeight: 700 }}>
                          ▶ {m.label}
                        </button>
                      ))}
                    </span>
                  )}
                </span>
                <span className="mono" style={{ fontSize: 16, color: "var(--dim)", textAlign: "right", width: 64, flex: "none" }}>
                  {len != null ? fmtTime(len) : "–:––"}
                  {c.playCount !== 1 && <span style={{ display: "block", fontSize: 13, color: "var(--cy)" }}>{c.playCount === 0 ? t("r.next.loop") : `×${c.playCount}`}</span>}
                  {measured[c.id] !== undefined && <span style={{ display: "block", fontSize: 13, color: "var(--amb)" }} title={t("r.next.measured")}>{t("r.next.reh", { t: fmtTime(measured[c.id]) })}</span>}
                  {c.swappedFrom && <span style={{ display: "block", fontSize: 10.5, color: "var(--amb)", fontWeight: 600 }}>{t("r.swapped")}</span>}
                </span>
                <span className="row-do">
                <button className="b btn btn-icon" tabIndex={-1} aria-label={t("r.next.previewAria")} title={t("r.next.previewTitle")}
                  onClick={(e) => { e.stopPropagation(); previewToggle(c); }}
                  style={{ height: 34, width: 34, background: previewId === c.id ? "var(--st)" : "var(--p3)", color: previewId === c.id ? "var(--bg)" : "var(--st)", fontWeight: 800 }}>
                  {previewId === c.id ? "■" : "H"}
                </button>
                <button className="b btn" tabIndex={-1} onClick={(e) => { e.stopPropagation(); useUi.getState().openDialog({ kind: "swap", cueId: c.id }); }} style={{ height: 34 }} title={t("r.swapTitle")}>{t("r.swap")}</button>
                {!standby && (
                  <>
                    <button className="b btn" tabIndex={-1} onClick={(e) => { e.stopPropagation(); skipTo(c.id); }} style={{ height: 34 }} title={t("r.next.skipTitle")}>{t("run.skipTo")}</button>
                    {playhead && <button className="b btn" tabIndex={-1} onClick={(e) => { e.stopPropagation(); void makeNext(c.id, playhead); }} style={{ height: 34, color: "var(--acc)", fontWeight: 700 }} title={t("r.next.makeNextTitle")}>{t("run.makeNext")}</button>}
                  </>
                )}
                </span>
              </div>
            </div>
          );
        })}
        {!rows.length && (
          <div style={{ padding: 16, color: "var(--mute)", fontSize: 14 }}>{search ? t("r.next.noMatch", { q: search }) : t("r.next.done")}</div>
        )}
      </div>
    </section>
  );
}
