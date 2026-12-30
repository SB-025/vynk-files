import { useEffect, useState } from "react";
import type { Work } from "./App";
import { api, type Wish } from "./api";
import { Heading } from "./Letters";

const kinds: [string, string][] = [["sftp", "SFTP server"], ["ftp", "FTP server"], ["drive", "Google Drive"], ["onedrive", "OneDrive"], ["dropbox", "Dropbox"]];
const nameOf = (kind: string) => kinds.find(([k]) => k === kind)![1];

/** Makes a connection to a server or a cloud account. */
export default function Connect({ close, done, work }: { close: () => void; done: (path: string) => void; work: Work }) {
  const [wish, setWish] = useState<Wish>({ name: "", kind: "sftp", host: "", port: "22", user: "", password: "", key: "", tls: true, keys: "", client: "", secret: "" });
  const [ready, setReady] = useState(true);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState("");
  /** An SFTP server's identity, which the user is asked to accept. */
  const [identity, setIdentity] = useState("");
  useEffect(() => void api.canConnect().then(setReady, () => {}), []);
  const server = wish.kind === "sftp" || wish.kind === "ftp";
  const set = (part: Partial<Wish>) => (setIdentity(""), setWish((w) => ({ ...w, keys: "", ...part })));
  const field = (label: string, key: "name" | "host" | "port" | "user" | "password" | "key" | "client" | "secret", hint = "") => (
    <label>
      {label}
      <input type={key === "password" || key === "secret" ? "password" : "text"} autoComplete="off" spellCheck={false} placeholder={hint} value={wish[key]} onChange={(e) => set({ [key]: e.target.value })} />
    </label>
  );
  const submit = async () => {
    setNote("");
    try {
      const w = { ...wish, name: wish.name.trim() || (server ? wish.host.trim() : nameOf(wish.kind)), host: wish.host.trim(), port: wish.port.trim(), user: wish.user.trim() };
      if (!ready) {
        setBusy("Downloading the helper…");
        if (!(await work("Downloading the helper for connections", api.getHelper))) return;
        setReady(true);
      }
      if (w.kind === "sftp" && !w.keys) {
        setBusy("Looking for the server…");
        const [keys, short] = await api.probe(w.host, w.port);
        setWish((old) => ({ ...old, keys }));
        return setIdentity(short);
      }
      setBusy(server ? "Connecting…" : "Sign in in your browser, then come back here…");
      const path = await work(`Connecting to ${w.name}`, (job) => api.connect(w, job));
      if (path) done(path);
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy("");
    }
  };
  return (
    <div className="veil peek">
      <form className="dialog" role="dialog" aria-label="Add a connection" onKeyDown={(e) => e.key === "Escape" && !busy && close()} onSubmit={(e) => (e.preventDefault(), void submit())}>
        <Heading text="Add a server or cloud account" />
        <div className="fields">
          <label>
            Kind
            <select value={wish.kind} disabled={!!busy} onChange={(e) => set({ kind: e.target.value, port: e.target.value === "ftp" ? "21" : "22" })}>
              {kinds.map(([k, n]) => <option key={k} value={k}>{n}</option>)}
            </select>
          </label>
          {field("Name to show", "name", server ? wish.host || "My server" : nameOf(wish.kind))}
        </div>
        {server ? (
          <>
            <div className="fields">{field("Address", "host", "files.example.com")}{field("Port", "port")}</div>
            <div className="fields">{field("User name", "user")}{field(wish.key ? "Password of the key" : "Password", "password")}</div>
            {wish.kind === "sftp" && <div className="fields">{field("Key file, if you use one instead of a password", "key", "C:\\Users\\me\\.ssh\\id_ed25519")}</div>}
            {wish.kind === "ftp" && (
              <>
                <label className="tick"><input type="checkbox" checked={wish.tls} onChange={(e) => set({ tls: e.target.checked })} /> Encrypt the connection</label>
                {!wish.tls && <p className="bad">Without encryption, others on the network can read your password and files. Use this only when the server can’t do better.</p>}
              </>
            )}
          </>
        ) : (
          <>
            <p>Your browser opens so that you can sign in with {nameOf(wish.kind)} itself. VynK Files never sees your password.</p>
            {wish.kind === "drive" && (
              <>
                <p>Google is ending the shared sign-in that this uses. If signing in is refused, make a free client ID in Google’s Cloud Console and enter it here.</p>
                <div className="fields">{field("Client ID (optional)", "client")}{field("Client secret", "secret")}</div>
              </>
            )}
          </>
        )}
        {identity && (
          <div className="identity">
            <p><b>Is this the right server?</b> It identifies itself with the codes below. If you got a code from whoever runs it, one of them must match. VynK Files remembers them and warns you if they ever change.</p>
            <pre>{identity}</pre>
          </div>
        )}
        {!ready && <p>The first time, VynK Files downloads a free helper called rclone (32 MB) from rclone.org and checks it.</p>}
        <p>Passwords are kept encrypted on this PC, for your Windows account only.</p>
        <div className="end">
          {(note || busy) && <span className={note ? "bad" : ""} role="alert">{note || busy}</span>}
          <button type="button" className="plain" disabled={!!busy} onClick={close}>Cancel</button>
          <button className="go" disabled={!!busy || (server && !wish.host.trim())}>{identity ? "Yes, connect" : server ? "Connect" : "Sign in"}</button>
        </div>
      </form>
    </div>
  );
}
