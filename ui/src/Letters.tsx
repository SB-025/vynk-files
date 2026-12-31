import { language } from "./i18n";
import type { CSSProperties } from "react";

/** Their letters are written as one: a word arrives as a whole. */
const joined = new Set(["ar", "fa", "hi", "km", "ta", "th"]);

/** Text whose letters arrive one after another, from thin to bold. Readers get it from the label of what it is in. */
export function Letters({ text }: { text: string }) {
  let i = 0;
  return (
    <span className="letters" aria-hidden key={text}>
      {text.split(" ").map((word, w) => (
        <span key={w}>
          {(joined.has(language) ? [word] : [...word]).map((c) => <span key={i} style={{ "--i": i++ } as CSSProperties}>{c}</span>)}
        </span>
      ))}
    </span>
  );
}

export const Heading = ({ text }: { text: string }) => <h1 aria-label={text}><Letters text={text} /></h1>;
