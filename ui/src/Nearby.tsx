import { t, told } from "./i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import type { Say, Work } from "./App";
import { api, type NearbyState } from "./api";
import { items, title } from "./format";
import { Heading } from "./Letters";

export type Parcel = { tab: number; ids: number[]; name: string };

/** Sending files to the user's other PCs: turning it on, pairing, and with a parcel, choosing where it goes. */
export default function Nearby({ parcel, close, say, work }: { parcel?: Parcel; close: () => void; say: Say; work: Work }) {
  const [state, setState] = useState<NearbyState>();
  const [name, setName] = useState<string>();
  const [address, setAddress] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const load = useCallback(() => void api.nearby().then(setState, (e) => setNote(told(e))), []);
  useEffect(() => {
    box.current?.focus();
    load();
    const timer = setInterval(load, 1500);
    return () => clearInterval(timer);
  }, [load]);
  const attempt = async (f: () => Promise<unknown>) => {
    setNote("");
    setBusy(true);
    try {
      await f();
    } catch (e) {
      setNote(told(e));
    } finally {
      setBusy(false);
      load();
    }
  };
  if (!state) return null;
  const set = (part: Partial<NearbyState>) => attempt(() => api.setNearby({ ...state, ...part }));
  const pair = (at: string) => attempt(async () => (await work(t("Pairing"), (job) => api.pair(at, job))) && (setAddress(""), say(t("The PCs are paired."))));
  const what = parcel && (parcel.ids.length === 1 ? parcel.name : items(parcel.ids.length));
  const send = (id: string, to: string) => {
    close();
    void work(t("Sending {0} to {1}", what, to), (job) => api.sendNear(parcel!.tab, parcel!.ids, id, job)).then((ok) => say(ok ? t("{0} has it.", to) : t("Stopped. Nothing was sent.")), say);
  };
  const paired = state.devices.filter((d) => d.paired);
  const others = state.devices.filter((d) => !d.paired);
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && !busy && close()}>
      <div className="dialog" role="dialog" aria-label={t("Send to another PC")} tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <Heading text={what ? t("Send to another PC") : t("Your other PCs")} />
        {what && <p>{what}</p>}
        {!state.on ? (
          <>
            <p>{t("Send files straight to your other PCs on the same network. They are encrypted on the way, go through no server, and the other PC always asks before it takes them.")}</p>
            <p>{t("VynK Files has to be open on both PCs with this turned on. Windows may ask whether VynK Files may use the network: allow it on private networks.")}</p>
          </>
        ) : (
          <>
            {paired.map((d) => (
              <div key={d.id} className="pc">
                <i className={d.address ? "here" : ""} />
                <span><b>{d.name}</b><small>{d.address ? t("On the network") : t("Not seen right now, but you can try")}</small></span>
                {parcel && <button className="go" onClick={() => send(d.id, d.name)}>{t("Send")}</button>}
                <button className="icon" aria-label={t("Forget {0}", d.name)} title={t("Forget this PC. It can’t send you anything any more.")} disabled={busy} onClick={() => void attempt(() => api.forgetPc(d.id))}><X size={15} /></button>
              </div>
            ))}
            {others.map((d) => (
              <div key={d.id} className="pc">
                <i className="here" />
                <span><b>{d.name}</b><small>{t("Not paired yet")}</small></span>
                <button className="plain" disabled={busy} onClick={() => void pair(d.address!)}>{t("Pair")}</button>
              </div>
            ))}
            {!state.devices.length && <p>{t("Looking for other PCs with VynK Files…")}</p>}
            <form className="fields" onSubmit={(e) => (e.preventDefault(), address.trim() && void pair(address.trim()))}>
              <label>{t("Not in the list? Type the other PC’s address")}<input value={address} placeholder="192.168.1.20" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
              </label>
              <button className="plain" disabled={busy || !address.trim()}>{t("Pair")}</button>
            </form>
            <div className="fields">
              <label>{t("This PC is called")}<input value={name ?? state.name} spellCheck={false} onChange={(e) => setName(e.target.value)} onBlur={() => name !== undefined && name !== state.name && void set({ name }).then(() => setName(undefined))} />
              </label>
              <p>{state.address ? t("Its address: {0}", state.address) : t("This PC is on no network.")}</p>
            </div>
            <p>{t("What arrives goes to {0}.", title(state.folder))}{" "}<button className="link" onClick={() => void api.pickFolder().then((folder) => void (folder && set({ folder })), say)}>{t("Change…")}</button>
            </p>
          </>
        )}
        <div className="end">
          <span className="bad" role="status">{note}</span>
          {state.on ? <button className="plain" disabled={busy} onClick={() => void set({ on: false })}>{t("Turn off")}</button> : <button className="go" disabled={busy} onClick={() => void set({ on: true })}>{t("Turn on")}</button>}
          <button className="plain" disabled={busy} onClick={close}>{t("Close")}</button>
        </div>
      </div>
    </div>
  );
}
