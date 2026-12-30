import { t, tn, told } from "./i18n";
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
        aria-label={t("Rename items")}
        onKeyDown={(e) => e.key === "Escape" && close()}
        onSubmit={(e) => {
          e.preventDefault();
          if (changed && !bad.length) run(rule);
        }}
      >
        <Heading text={t("Rename {0} items", count(ids.length))} />
        <div className="tabs2" role="tablist">
          <button type="button" role="tab" aria-selected={rule.base === null} onClick={() => setRule(none)}>{t("Change part of the names")}</button>
          <button type="button" role="tab" aria-selected={rule.base !== null} onClick={() => setRule({ ...none, base: "" })}>{t("One name with numbers")}</button>
        </div>
        <div className="fields">
          {rule.base === null ? (
            <>
              {text(t("Find"), "find")}
              {text(t("Replace with"), "replace")}
              {text(t("Add in front"), "before")}
              {text(t("Add at the end"), "after")}
            </>
          ) : (
            <>
              <label>{t("Name")}<input ref={first} value={rule.base} placeholder={t("Holiday")} spellCheck={false} onChange={(e) => set({ base: e.target.value })} />
              </label>
              <label>{t("Start at")}<input type="number" min={0} max={999999} value={rule.start} onChange={(e) => set({ start: Math.min(999999, Math.max(0, Math.floor(Number(e.target.value)))) })} />
              </label>
            </>
          )}
          <label>{t("Letters")}<select value={rule.case} onChange={(e) => set({ case: e.target.value as Rule["case"] })}>
              <option value="">{t("As they are")}</option>
              <option value="lower">{t("all small")}</option>
              <option value="upper">{t("ALL LARGE")}</option>
            </select>
          </label>
        </div>
        <div className="scroll">
          {plan.slice(0, 200).map((p, i) => (
            <div key={i} className="newname">
              <span title={p.old}>{p.old}</span>
              <span title={p.problem ? told(p.problem) : p.new} className={p.problem ? "bad" : p.new === p.old ? "same" : ""}>{p.problem ? told(p.problem) : p.new}</span>
            </div>
          ))}
          {plan.length > 200 && <p>{t("…and {0} more.", count(plan.length - 200))}</p>}
        </div>
        <div className="end">
          {bad.length > 0 && <span className="bad">{tn(bad.length, "{0} name has a problem.", "{0} names have a problem.")}</span>}
          <button type="button" className="plain" onClick={close}>{t("Cancel")}</button>
          <button className="go" disabled={!changed || bad.length > 0}>{changed ? t("Rename {0}", count(changed)) : t("Rename")}</button>
        </div>
      </form>
    </div>
  );
}
