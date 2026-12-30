import { t, told } from "./i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import type { Say, Work } from "./App";
import { api, type FolderRule, type RuleStep, type Then, type When } from "./api";
import { count, items, join, parent, title } from "./format";
import { Heading } from "./Letters";
import { report } from "./job";

const kinds: [string, string][] = [["document", t("Documents")], ["picture", t("Pictures")], ["video", t("Videos")], ["music", t("Music")], ["archive", t("Archives")], ["app", t("Programs")], ["code", t("Code")], ["data", t("Data")], ["other", t("Everything else")]];
const conditions: [When["what"], string][] = [["ending", t("Ending is")], ["name", t("Name contains")], ["kind", t("Kind is")], ["larger", t("Larger than (MB)")], ["smaller", t("Smaller than (MB)")], ["older", t("Older than (days)")], ["newer", t("Newer than (days)")], ["any", t("Every file")]];
const subs: [string, string][] = [["", t("Straight into it")], ["{kind}", t("Into a folder for each kind")], ["{ending}", t("Into a folder for each ending")], ["{year}", t("Into a folder for each year")], ["{year}\\{month}", t("Into a folder for each month")]];

const first = (what: When["what"]): When => {
  if (what === "any") return { what };
  if (what === "kind") return { what, value: "document" };
  if (what === "ending" || what === "name") return { what, value: "" };
  return { what, value: what === "larger" || what === "smaller" ? 100 : 30 };
};
const worded = (w: When) => {
  const name = conditions.find(([k]) => k === w.what)![1];
  return w.what === "any" ? name : `${name} ${w.what === "kind" ? kinds.find(([k]) => k === w.value)?.[1] : w.value}`;
};

/** Folder rules: what is to happen with files that turn up in a folder. */
export default function Rules({ folder, close, say, work }: { folder: string; close: () => void; say: Say; work: Work }) {
  const [rules, setRules] = useState<FolderRule[]>();
  const [edited, setEdited] = useState<{ at: number; rule: FolderRule } | null>(null);
  const [plan, setPlan] = useState<{ steps: RuleStep[]; more: number } | null>(null);
  const [note, setNote] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.focus();
    api.rules().then(setRules, say);
  }, [say]);
  const save = async (next: FolderRule[]) => {
    setNote("");
    // shown at once, and taken back when it can't be saved
    const before = rules;
    setRules(next);
    try {
      await api.setRules(next);
      setPlan(null);
      return true;
    } catch (e) {
      setRules(before);
      setNote(told(e));
      return false;
    }
  };
  const look = () => api.planRules().then(setPlan, (e) => setNote(told(e)));
  const apply = async () => {
    try {
      const r = await work(t("Sorting files"), (job) => api.applyRules(job));
      setPlan(null);
      report(say, r, t("Sorted #."));
    } catch (e) {
      setNote(told(e));
    }
  };
  const fresh = (): FolderRule => ({ name: "", folder, auto: false, when: [first("ending")], then: { what: "move", to: "", sub: "" } });
  const summary = (r: FolderRule) => `${title(r.folder)}: ${r.when.map(worded).join(", ")} → ${r.then.what === "recycle" ? t("Recycle Bin") : r.then.what === "rename" ? r.then.name : title(r.then.to) + (r.then.sub && `\\${r.then.sub}`)}`;
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && !edited && close()}>
      <div className="dialog wide" role="dialog" aria-label={t("Folder rules")} tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && (edited ? setEdited(null) : close())}>
        <Heading text={t("Folder rules")} />
        {edited ? (
          <Edit rule={edited.rule} set={(rule) => (setNote(""), setEdited({ ...edited, rule }))} say={say} />
        ) : (
          <>
            <p>{t("Sort files as they arrive: move, rename or recycle them. Files are never deleted for good or replaced, and it can be undone.")}</p>
            <div className="scroll">
              {rules?.map((r, i) => (
                <div key={i} className="rule">
                  <button className="what" title={t("Change this rule")} onClick={() => setEdited({ at: i, rule: r })}>
                    <b>{r.name || t("Rule {0}", i + 1)}</b>
                    <small>{summary(r)}</small>
                  </button>
                  <label title={t("Checks the folder every few seconds while VynK Files is open")}>
                    <input type="checkbox" checked={r.auto} onChange={(e) => void save(rules.map((x, k) => (k === i ? { ...x, auto: e.target.checked } : x)))} />{t("By itself")}</label>
                  <button className="icon" aria-label={t("Remove {0}", r.name || t("Rule {0}", i + 1))} title={t("Remove this rule. No files are touched.")} onClick={() => void save(rules.filter((_, k) => k !== i))}><X size={15} /></button>
                </div>
              ))}
              {rules?.length === 0 && <p>{t("There are no rules yet.")}</p>}
              {plan && (
                <>
                  <h2>{plan.steps.length ? t("This would happen") : t("No file fits a rule right now.")}</h2>
                  {plan.steps.map((s) => (
                    <div key={s.from} className="newname">
                      <span title={s.from}>{title(s.from)}</span>
                      <span title={s.to ?? undefined}>{s.to === null ? t("Recycle Bin") : parent(s.to) === parent(s.from) ? title(s.to) : join(title(parent(s.to)), title(s.to))}</span>
                    </div>
                  ))}
                  {plan.more > 0 && <p>{t("…and {0} more.", count(plan.more))}</p>}
                </>
              )}
            </div>
          </>
        )}
        <div className="end">
          <span className="bad" role="status">{note}</span>
          {edited ? (
            <>
              <button className="plain" onClick={() => (setNote(""), setEdited(null))}>{t("Cancel")}</button>
              <button className="go" onClick={async () => (await save(edited.at < 0 ? [...(rules ?? []), edited.rule] : rules!.map((r, i) => (i === edited.at ? edited.rule : r)))) && setEdited(null)}>{t("Save the rule")}</button>
            </>
          ) : (
            <>
              <button className="plain" onClick={() => setEdited({ at: -1, rule: fresh() })}>{t("New rule…")}</button>
              {!!rules?.length && !plan?.steps.length && <button className="plain" onClick={() => void look()}>{t("See what would happen")}</button>}
              {!!plan?.steps.length && <button className="go" onClick={() => void apply()}>{t("Do it: {0}", items(plan.steps.length + plan.more))}</button>}
              <button className="plain" onClick={close}>{t("Close")}</button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function Edit({ rule, set, say }: { rule: FolderRule; set: (r: FolderRule) => void; say: Say }) {
  const then = (what: Then["what"]) => set({ ...rule, then: what === "move" ? { what, to: "", sub: "" } : what === "rename" ? { what, name: "{date} {name}" } : { what } });
  const change = (i: number, w: When) => set({ ...rule, when: rule.when.map((x, k) => (k === i ? w : x)) });
  const pick = useCallback((f: (path: string) => void) => () => void api.pickFolder().then((p) => p && f(p), say), [say]);
  const folder = (label: string, value: string, f: (path: string) => void) => (
    <label className="path">
      {label}
      <span>
        <input value={value} spellCheck={false} onChange={(e) => f(e.target.value)} />
        <button type="button" className="plain" aria-label={t("Choose: {0}", label)} onClick={pick(f)}>{t("Choose…")}</button>
      </span>
    </label>
  );
  return (
    <div className="scroll edit">
      <div className="fields">
        <label>{t("Name of the rule")}<input autoFocus value={rule.name} placeholder={t("Bills")} spellCheck={false} onChange={(e) => set({ ...rule, name: e.target.value })} /></label>
      </div>
      <div className="fields">{folder(t("Look after this folder"), rule.folder, (p) => set({ ...rule, folder: p }))}</div>
      <h2>{t("For files where all of this is so")}</h2>
      {rule.when.map((w, i) => (
        <div key={i} className="cond fields">
          <select aria-label={t("Condition")} value={w.what} onChange={(e) => change(i, first(e.target.value as When["what"]))}>
            {conditions.map(([k, n]) => <option key={k} value={k}>{n}</option>)}
          </select>
          {w.what === "any" ? <span /> : w.what === "kind" ? (
            <select aria-label={t("Kind")} value={w.value} onChange={(e) => change(i, { ...w, value: e.target.value })}>{kinds.map(([k, n]) => <option key={k} value={k}>{n}</option>)}</select>
          ) : w.what === "ending" || w.what === "name" ? (
            <input aria-label={t("Text")} value={w.value} placeholder={w.what === "ending" ? t("pdf, docx") : ""} spellCheck={false} onChange={(e) => change(i, { ...w, value: e.target.value })} />
          ) : (
            <input aria-label={t("Number")} type="number" min={0} value={w.value} onChange={(e) => change(i, { ...w, value: Math.max(0, Number(e.target.value)) } as When)} />
          )}
          <button className="icon" aria-label={t("Remove this condition")} disabled={rule.when.length === 1} onClick={() => set({ ...rule, when: rule.when.filter((_, k) => k !== i) })}><X size={14} /></button>
        </div>
      ))}
      <button className="link" onClick={() => set({ ...rule, when: [...rule.when, first("name")] })}>{t("Add a condition")}</button>
      <h2>{t("Do this")}</h2>
      <div className="fields">
        <select aria-label={t("What to do")} value={rule.then.what} onChange={(e) => then(e.target.value as Then["what"])}>
          <option value="move">{t("Move them to a folder")}</option>
          <option value="rename">{t("Give them a new name")}</option>
          <option value="recycle">{t("Move them to the Recycle Bin")}</option>
        </select>
        {rule.then.what === "move" && (
          <select aria-label={t("How to sort")} value={rule.then.sub} onChange={(e) => rule.then.what === "move" && set({ ...rule, then: { ...rule.then, sub: e.target.value } })}>
            {(subs.some(([s]) => rule.then.what === "move" && s === rule.then.sub) ? subs : [...subs, [rule.then.sub, rule.then.sub] as [string, string]]).map(([s, n]) => <option key={s} value={s}>{n}</option>)}
          </select>
        )}
      </div>
      {rule.then.what === "move" && <div className="fields">{folder(t("Move to"), rule.then.to, (to) => rule.then.what === "move" && set({ ...rule, then: { ...rule.then, to } }))}</div>}
      {rule.then.what === "rename" && (
        <div className="fields">
          <label>{t("New name")}<input value={rule.then.name} spellCheck={false} onChange={(e) => set({ ...rule, then: { what: "rename", name: e.target.value } })} />
          </label>
          <p>{t("{name}, {date}, {year}, {month}, {day} and {kind} are filled in for each file. The ending stays.")}</p>
        </div>
      )}
      <p>
        <label><input type="checkbox" checked={rule.auto} onChange={(e) => set({ ...rule, auto: e.target.checked })} />{" "}{t("Do this by itself while VynK Files is open, also with files that are there already")}</label>
      </p>
    </div>
  );
}
