import { useState } from "react";
import { Heading } from "./Letters";

/** Asks for an archive's password until it is right or given up. */
export default function Password({ name, tries, done }: { name: string; tries: (word: string) => Promise<boolean>; done: (open: boolean) => void }) {
  const [word, setWord] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <div className="veil peek">
      <form
        className="dialog"
        role="dialog"
        aria-label="Password"
        onKeyDown={(e) => e.key === "Escape" && done(false)}
        onSubmit={(e) => {
          e.preventDefault();
          setBusy(true);
          setNote("");
          tries(word).then((right) => (right ? done(true) : setNote("That isn’t the right password.")), (why) => setNote(String(why))).finally(() => setBusy(false));
        }}
      >
        <Heading text="This archive has a password" />
        <div className="fields">
          <label>
            Password for {name}
            <input type="password" autoFocus autoComplete="off" value={word} onChange={(e) => setWord(e.target.value)} />
          </label>
        </div>
        <p>VynK Files forgets it when you close the app.</p>
        <div className="end">
          {note && <span className="bad" role="alert">{note}</span>}
          <button type="button" className="plain" onClick={() => done(false)}>Cancel</button>
          <button className="go" disabled={!word || busy}>Open</button>
        </div>
      </form>
    </div>
  );
}
