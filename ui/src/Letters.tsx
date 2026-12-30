import { type CSSProperties, useEffect, useState } from "react";
import { moves } from "./theme";

/** Text whose letters arrive one after another, from thin to bold. Readers get it from the label of what it is in. */
export function Letters({ text }: { text: string }) {
  let i = 0;
  return (
    <span className="letters" aria-hidden key={text}>
      {text.split(" ").map((word, w) => (
        <span key={w}>
          {[...word].map((c) => <span key={i} style={{ "--i": i++ } as CSSProperties}>{c}</span>)}
        </span>
      ))}
    </span>
  );
}

export const Heading = ({ text }: { text: string }) => <h1 aria-label={text}><Letters text={text} /></h1>;

const words = ["anything.", "photos.", "bills.", "homework.", "music.", "that one file."];

/** The large line on Home. Its last word keeps changing while it can be seen. */
export function Hero({ visible }: { visible: boolean }) {
  const [at, setAt] = useState(0);
  useEffect(() => {
    if (!visible) return;
    const timer = setInterval(() => !document.hidden && moves() && setAt((n) => (n + 1) % words.length), 3200);
    return () => clearInterval(timer);
  }, [visible]);
  return (
    <h1 className="hero" aria-label="Find anything.">
      <Letters text="Find" /> <b><Letters key={at} text={words[at]} /></b>
    </h1>
  );
}
