import { t } from "./i18n";
import { useVirtualizer } from "@tanstack/react-virtual";
import { listen } from "@tauri-apps/api/event";
import { ChevronRight } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import { api, type Row, type Status, type ViewSpec } from "./api";
import { join, title } from "./format";
import { FileIcon } from "./icons";
import { base } from "./job";

// far from the numbers of the panes, but still this window's
let next = base + 500_000;

/** A folder beside the open one, in the view with columns. */
export default memo(function Column({ path, spec, child, open }: { path: string; spec: Pick<ViewSpec, "sort" | "desc" | "showHidden">; child?: string; open: (folder: string, item: string | null) => void }) {
  const [tab] = useState(() => next++);
  const [status, setStatus] = useState<Status | null>(null);
  const [rows, setRows] = useState<Map<number, Row>>(new Map());
  const box = useRef<HTMLDivElement>(null);
  const { sort, desc, showHidden } = spec;
  useEffect(() => {
    const accept = (s: Status) => setStatus((old) => (!old || s.version > old.version ? s : old));
    const off = listen<Status>("status", (e) => e.payload.tab === tab && accept(e.payload));
    api.open(tab, path, { sort, desc, showHidden, filter: "", group: "none" }).then(accept, () => {});
    return () => {
      void off.then((f) => f());
      void api.closeTab(tab);
    };
  }, [tab, path, sort, desc, showHidden]);
  const total = status?.count ?? 0;
  const virtual = useVirtualizer({ count: total, getScrollElement: () => box.current, estimateSize: () => 30, overscan: 10 });
  const shown = virtual.getVirtualItems();
  const [first, last] = [shown[0]?.index ?? 0, shown.at(-1)?.index ?? -1];
  useEffect(() => {
    if (last < 0) return;
    let stale = false;
    api.rows(tab, first, last + 1).then((r) => stale || setRows(new Map(r.rows.map((row, i) => [r.start + i, row]))), () => {});
    return () => void (stale = true);
  }, [tab, status?.version, first, last]);
  useEffect(() => {
    if (child && total) api.locate(tab, child).then((f) => f && virtual.scrollToIndex(f[0]), () => {});
  }, [tab, child, total > 0]);
  return (
    <div className="column" ref={box} role="group" aria-label={title(path)} data-drop={path}>
      <div className="rows" style={{ height: virtual.getTotalSize() }}>
        {shown.map((v) => {
          const row = rows.get(v.index);
          return row && (
            <button key={v.key} tabIndex={-1} className={`beam${row.name === child ? " on" : ""}${row.hidden ? " dim" : ""}`} style={{ transform: `translateY(${v.start}px)` }} title={row.name} data-drop={row.dir ? join(path, row.name) : undefined} onClick={() => (row.dir ? open(join(path, row.name), null) : open(path, row.name))}>
              <FileIcon name={row.name} dir={row.dir} />
              <span>{row.name}</span>
              {row.dir && <ChevronRight size={13} />}
            </button>
          );
        })}
      </div>
      {status && !status.loading && !total && <p>{status.error ? t("This folder can’t be read.") : t("Empty")}</p>}
    </div>
  );
});
