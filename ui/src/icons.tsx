import {
  Cloud, Smartphone,
  AppWindow, Archive, Disc, Download, File, FileCode, FileSpreadsheet, FileText, Film, Folder, HardDrive, Image, type LucideIcon, Monitor, Music, Network, Presentation, Usb,
} from "lucide-react";
import { memo } from "react";
import { ext } from "./format";

const groups: [string, LucideIcon, string][] = [
  ["image", Image, "png jpg jpeg gif webp bmp svg heic avif ico tif tiff raw cr2 nef psd"],
  ["video", Film, "mp4 mkv mov avi webm wmv m4v"],
  ["audio", Music, "mp3 wav flac m4a ogg opus aac wma"],
  ["archive", Archive, "zip 7z rar tar gz xz bz2 zst iso cab"],
  ["sheet", FileSpreadsheet, "xls xlsx csv ods tsv"],
  ["slides", Presentation, "ppt pptx odp key"],
  ["text", FileText, "txt md pdf doc docx rtf odt log epub"],
  ["code", FileCode, "js ts tsx jsx rs py java c cpp h cs go rb php html css json xml yml yaml toml sh ps1 bat cmd sql"],
  ["app", AppWindow, "exe msi appx msix lnk"],
];
const byExt = new Map(groups.flatMap(([kind, Icon, list]) => list.split(" ").map((e) => [e, { kind, Icon }] as const)));

export const FileIcon = memo(({ name, dir, size = 18 }: { name: string; dir: boolean; size?: number }) => {
  if (dir) return <Folder className="ico folder" size={size} strokeWidth={size > 40 ? 1.2 : 2} />;
  const g = byExt.get(ext(name));
  const Icon = g?.Icon ?? File;
  return <Icon className={`ico ${g?.kind ?? "file"}`} size={size} strokeWidth={size > 40 ? 1.2 : 2} />;
});

const places: Record<string, LucideIcon> = {
  desktop: Monitor, documents: FileText, downloads: Download, pictures: Image, music: Music, videos: Film, disk: HardDrive, usb: Usb, network: Network, cd: Disc, cloud: Cloud, phone: Smartphone,
};
export const PlaceIcon = ({ kind, size = 17 }: { kind: string; size?: number }) => {
  const Icon = places[kind] ?? Folder;
  return <Icon size={size} />;
};
