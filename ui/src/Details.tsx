import { t, tn } from "./i18n";
import { useEffect, useState } from "react";
import { api, type Row } from "./api";
import { count, items, size, when } from "./format";
import { nextJob, useStep } from "./job";
import { Thumb } from "./Preview";

/** What there is to know about the chosen item, beside the list. */
export default function Details({ tab, row, ids, packed }: { tab: number; row?: Row; ids: number[]; packed: boolean }) {
  const one = ids.length === 1 && row?.id === ids[0] ? row : undefined;
  const [facts, setFacts] = useState<{ key: string; created: number | null; facts: [string, string][] } | null>(null);
  const key = one && !packed ? `${one.id}/${one.modified}/${one.name}` : "";
  useEffect(() => {
    if (!key || !one) return;
    let gone = false;
    // not for every item that is only passed by with the arrow keys
    const wait = setTimeout(() => api.details(tab, one.id).then((d) => gone || setFacts({ key, ...d }), () => {}), 120);
    return () => {
      gone = true;
      clearTimeout(wait);
    };
  }, [key, tab]);
  const known = facts?.key === key ? facts : null;
  return (
    <aside className="details" aria-label={t("Details")}>
      {!ids.length ? (
        <p>{t("Choose a file to see more about it.")}</p>
      ) : (
        <>
          {one ? <div className="big"><Thumb plain={packed} tab={tab} row={one} px={208} /></div> : null}
          <b>{one ? one.name : items(ids.length)}</b>
          <dl>
            {one && !one.dir && <><dt>{t("Size")}</dt><dd>{size(one.size)}</dd></>}
            {(!one || one.dir) && !packed && <Total key={ids.join()} tab={tab} ids={ids} at={!one} />}
            {one && when(one.modified) && <><dt>{t("Changed")}</dt><dd>{when(one.modified)}</dd></>}
            {known?.created && <><dt>{t("Created")}</dt><dd>{when(known.created)}</dd></>}
            {known?.facts.map(([k, v]) => <div key={k}><dt>{t(k)}</dt><dd>{v}</dd></div>)}
          </dl>
        </>
      )}
    </aside>
  );
}

/** The size of folders is added up only when asked for: it can take a while. */
function Total({ tab, ids }: { tab: number; ids: number[]; at: boolean }) {
  const [job, setJob] = useState(0);
  const [sum, setSum] = useState<{ size: number; files: number } | null>(null);
  const step = useStep(job);
  useEffect(() => {
    if (!job) return;
    let gone = false;
    api.folderSize(tab, ids, job).then((s) => gone || setSum(s), () => {});
    return () => {
      gone = true;
      void api.cancel(job);
    };
  }, [job]);
  return (
    <>
      <dt>{t("Size")}</dt>
      <dd>{sum ? <>{size(sum.size)}<small> {tn(sum.files, "in {0} file", "in {0} files")}</small></> : job ? t("Adding up… {0}", step ? count(step.done) : "") : <button className="link" onClick={() => setJob(nextJob())}>{t("Add it up")}</button>}</dd>
    </>
  );
}
