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
  const load = useCallback(() => void api.nearby().then(setState, (e) => setNote(String(e))), []);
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
      setNote(String(e));
    } finally {
      setBusy(false);
      load();
    }
  };
  if (!state) return null;
  const set = (part: Partial<NearbyState>) => attempt(() => api.setNearby({ ...state, ...part }));
  const pair = (at: string) => attempt(async () => (await work("Pairing", (job) => api.pair(at, job))) && (setAddress(""), say("The PCs are paired.")));
  const what = parcel && (parcel.ids.length === 1 ? parcel.name : items(parcel.ids.length));
  const send = (id: string, to: string) => {
    close();
    void work(`Sending ${what} to ${to}`, (job) => api.sendNear(parcel!.tab, parcel!.ids, id, job)).then((ok) => say(ok ? `${to} has it.` : "Stopped. Nothing was sent."), say);
  };
  const paired = state.devices.filter((d) => d.paired);
  const others = state.devices.filter((d) => !d.paired);
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && !busy && close()}>
      <div className="dialog" role="dialog" aria-label="Send to another PC" tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && !busy && close()}>
        <Heading text={what ? "Send to another PC" : "Your other PCs"} />
        {what && <p>{what}</p>}
        {!state.on ? (
          <>
            <p>Send files straight to your other PCs on the same network. They are encrypted on the way, go through no server, and the other PC always asks before it takes them.</p>
            <p>VynK Files has to be open on both PCs with this turned on. Windows may ask whether VynK Files may use the network: allow it on private networks.</p>
          </>
        ) : (
          <>
            {paired.map((d) => (
              <div key={d.id} className="pc">
                <i className={d.address ? "here" : ""} />
                <span><b>{d.name}</b><small>{d.address ? "On the network" : "Not seen right now, but you can try"}</small></span>
                {parcel && <button className="go" onClick={() => send(d.id, d.name)}>Send</button>}
                <button className="icon" aria-label={`Forget ${d.name}`} title="Forget this PC. It can’t send you anything any more." disabled={busy} onClick={() => void attempt(() => api.forgetPc(d.id))}><X size={15} /></button>
              </div>
            ))}
            {others.map((d) => (
              <div key={d.id} className="pc">
                <i className="here" />
                <span><b>{d.name}</b><small>Not paired yet</small></span>
                <button className="plain" disabled={busy} onClick={() => void pair(d.address!)}>Pair</button>
              </div>
            ))}
            {!state.devices.length && <p>Looking for other PCs with VynK Files…</p>}
            <form className="fields" onSubmit={(e) => (e.preventDefault(), address.trim() && void pair(address.trim()))}>
              <label>
                Not in the list? Type the other PC’s address
                <input value={address} placeholder="192.168.1.20" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
              </label>
              <button className="plain" disabled={busy || !address.trim()}>Pair</button>
            </form>
            <div className="fields">
              <label>
                This PC is called
                <input value={name ?? state.name} spellCheck={false} onChange={(e) => setName(e.target.value)} onBlur={() => name !== undefined && name !== state.name && void set({ name }).then(() => setName(undefined))} />
              </label>
              <p>{state.address ? `Its address: ${state.address}` : "This PC is on no network."}</p>
            </div>
            <p>
              What arrives goes to {title(state.folder)}. <button className="link" onClick={() => void api.pickFolder().then((folder) => void (folder && set({ folder })), say)}>Change…</button>
            </p>
          </>
        )}
        <div className="end">
          <span className="bad" role="status">{note}</span>
          {state.on ? <button className="plain" disabled={busy} onClick={() => void set({ on: false })}>Turn off</button> : <button className="go" disabled={busy} onClick={() => void set({ on: true })}>Turn on</button>}
          <button className="plain" disabled={busy} onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
