import { t } from "./i18n";
import { X } from "lucide-react";
import { useEffect, useState } from "react";
import { api, fileUrl, type Row } from "./api";
import { ext, size, when } from "./format";
import { FileIcon } from "./icons";

const kinds: Record<string, string> = Object.fromEntries(
  Object.entries({
    image: "png jpg jpeg jfif gif webp bmp svg avif ico",
    video: "mp4 m4v mov webm mkv",
    audio: "mp3 wav flac m4a ogg opus",
    pdf: "pdf",
  }).flatMap(([kind, list]) => list.split(" ").map((e) => [e, kind])),
);
const pictured = new Set("png jpg jpeg jfif gif webp bmp avif ico tif tiff heic heif raw cr2 nef arw dng psd mp4 m4v mov mkv webm avi wmv pdf docx pptx xlsx".split(" "));

/** A small picture of the file's content, or its icon where there is none. */
export function Thumb({ tab, row, px, plain }: { tab: number; row: Row; px: number; plain?: boolean }) {
  const [failed, setFailed] = useState("");
  const key = `${row.id}/${row.modified}`;
  if (plain || row.dir || !pictured.has(ext(row.name)) || failed === key) return <FileIcon name={row.name} dir={row.dir} size={px > 40 ? 56 : 18} />;
  return <img className="thumb" src={fileUrl("thumb", tab, row, px > 40 ? 160 : 48)} width={px} height={px} loading="lazy" draggable={false} alt="" onError={() => setFailed(key)} />;
}

/** The quick look at a file (Space). The arrow keys go on working in the list behind it. */
export default function Preview({ tab, row, close, open }: { tab: number; row: Row; close: () => void; open: () => void }) {
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="sheet" role="dialog" aria-label={t("Preview of {0}", row.name)}>
        <header>
          <b>{row.name}</b>
          <span>{[row.dir ? t("Folder") : size(row.size), when(row.modified)].filter(Boolean).join(", ")}</span>
          <button className="plain" onClick={open}>{t("Open")}</button>
          <button className="icon" aria-label={t("Close preview")} title={t("Close (Space)")} onClick={close}><X size={17} /></button>
        </header>
        <Content key={`${row.id}/${row.modified}`} tab={tab} row={row} />
      </div>
    </div>
  );
}

function Content({ tab, row }: { tab: number; row: Row }) {
  const kind = row.dir ? "other" : (kinds[ext(row.name)] ?? "text");
  const [failed, setFailed] = useState(false);
  const [text, setText] = useState<{ text: string; more: boolean } | null>();
  useEffect(() => {
    let gone = false;
    if (kind === "text") api.previewText(tab, row.id).then((t) => gone || setText(t), () => gone || setText(null));
    return () => {
      gone = true;
    };
  }, [kind, tab, row.id]);

  const url = fileUrl("file", tab, row);
  const fail = () => setFailed(true);
  if (!failed) {
    if (kind === "image") return <div className="stage"><img src={url} alt={row.name} onError={fail} /></div>;
    if (kind === "video") return <div className="stage"><video src={url} controls autoPlay onError={fail} /></div>;
    if (kind === "audio") return <div className="stage"><audio src={url} controls autoPlay onError={fail} /></div>;
    if (kind === "pdf") return <iframe src={url} title={row.name} />;
    if (kind === "text" && text === undefined) return <div className="stage" />;
    if (kind === "text" && text) return <pre tabIndex={0}>{text.text || t("This file is empty.")}{text.more && t("\n\n… Only the beginning is shown.")}</pre>;
  }
  return <Picture tab={tab} row={row} />;
}

/** For everything else: what Windows itself has as a picture, then the icon. */
function Picture({ tab, row }: { tab: number; row: Row }) {
  const [kind, setKind] = useState<"thumb" | "icon">(row.dir ? "icon" : "thumb");
  const [none, setNone] = useState(false);
  return (
    <div className="stage">
      {none ? <FileIcon name={row.name} dir={row.dir} size={96} /> : <img src={fileUrl(kind, tab, row, kind === "thumb" ? 1024 : 128)} alt="" onError={() => (kind === "icon" ? setNone(true) : setKind("icon"))} />}
      {kind === "icon" && !row.dir && <p>{t("There's no preview for this kind of file.")}</p>}
    </div>
  );
}
