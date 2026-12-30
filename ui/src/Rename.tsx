import { useEffect, useRef, useState } from "react";
import type { Say } from "./App";
import { api, type Plan, type Rule } from "./api";
import { count } from "./format";
import { Heading } from "./Letters";

const none: Rule = { base: null, start: 1, find: "", replace: "", before: "", after: "", case: "" };

/** New names for many items at once, shown before anything changes. */
export default function Rename({ tab, ids, close, say, run }: { tab: number; ids: number[]; close: () => void; say: Say; run: (rule: Rule) => void }) {
  const [rule, setRule] = useState<Rule>(none);
  const [plan, setPlan] = useState<Plan[]>([]);
  const first = useRef<HTMLInputElement>(null);
  const latest = useRef(0);
  useEffect(() => first.current?.focus(), [rule.base === null]);
  useEffect(() => {
    const mine = ++latest.current;
    api.planNames(tab, ids, rule).then((p) => mine === latest.current && setPlan(p), say);
  }, [rule, tab, ids, say]);
  const set = (part: Partial<Rule>) => setRule((r) => ({ ...r, ...part }));
  const changed = plan.filter((p) => p.new !== p.old).length;
  const bad = plan.filter((p) => p.problem);
  const text = (label: string, key: "find" | "replace" | "before" | "after") => (
    <label>
      {label}
      <input ref={key === "find" ? first : undefined} value={rule[key]} spellCheck={false} onChange={(e) => set({ [key]: e.target.value })} />
    </label>
  );
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <form
        className="dialog wide"
        role="dialog"
        aria-label="Rename items"
        onKeyDown={(e) => e.key === "Escape" && close()}
        onSubmit={(e) => {
          e.preventDefault();
          if (changed && !bad.length) run(rule);
        }}
      >
        <Heading text={`Rename ${count(ids.length)} items`} />
        <div className="tabs2" role="tablist">
          <button type="button" role="tab" aria-selected={rule.base === null} onClick={() => setRule(none)}>Change part of the names</button>
          <button type="button" role="tab" aria-selected={rule.base !== null} onClick={() => setRule({ ...none, base: "" })}>One name with numbers</button>
        </div>
        <div className="fields">
          {rule.base === null ? (
            <>
              {text("Find", "find")}
              {text("Replace with", "replace")}
              {text("Add in front", "before")}
              {text("Add at the end", "after")}
            </>
          ) : (
            <>
              <label>
                Name
                <input ref={first} value={rule.base} placeholder="Holiday" spellCheck={false} onChange={(e) => set({ base: e.target.value })} />
              </label>
              <label>
                Start at
                <input type="number" min={0} max={999999} value={rule.start} onChange={(e) => set({ start: Math.min(999999, Math.max(0, Math.floor(Number(e.target.value)))) })} />
              </label>
            </>
          )}
          <label>
            Letters
            <select value={rule.case} onChange={(e) => set({ case: e.target.value as Rule["case"] })}>
              <option value="">As they are</option>
              <option value="lower">all small</option>
              <option value="upper">ALL LARGE</option>
            </select>
          </label>
        </div>
        <div className="scroll">
          {plan.slice(0, 200).map((p, i) => (
            <div key={i} className="newname">
              <span title={p.old}>{p.old}</span>
              <span title={p.problem ?? p.new} className={p.problem ? "bad" : p.new === p.old ? "same" : ""}>{p.problem ?? p.new}</span>
            </div>
          ))}
          {plan.length > 200 && <p>…and {count(plan.length - 200)} more.</p>}
        </div>
        <div className="end">
          {bad.length > 0 && <span className="bad">{count(bad.length)} {bad.length === 1 ? "name has" : "names have"} a problem.</span>}
          <button type="button" className="plain" onClick={close}>Cancel</button>
          <button className="go" disabled={!changed || bad.length > 0}>{changed ? `Rename ${count(changed)}` : "Rename"}</button>
        </div>
      </form>
    </div>
  );
}
