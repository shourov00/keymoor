// The core calls these; it decides about conflicts, retries and progress.

export interface PageFiles {
  walk(path: string): Promise<string>;
  meta(path: string): Promise<string>;
  make_dir(path: string): Promise<void>;
  read_at(path: string, offset: number, length: number): Promise<Uint8Array>;
  write_at(path: string, offset: number, data: Uint8Array): Promise<void>;
  complete(path: string): Promise<void>;
}

export type Outside =
  /** Files with the path each gets below the destination; folders are implied by the paths. */
  | { type: "files"; root: string; items: { path: string; file: File }[] }
  | { type: "folder"; handle: FileSystemDirectoryHandle }
  | { type: "download"; folder: boolean };

interface Entry { path: string; folder?: boolean; size?: number; modified?: number }
const seconds = (ms: number) => Math.floor(ms / 1000);
const no = () => Promise.reject(new Error("This is not possible here."));

export class Upload implements PageFiles {
  private files = new Map<string, File>();
  private entries: Entry[] = [];
  constructor(items: { path: string; file: File }[]) {
    const folders = new Set<string>();
    for (const { path, file } of items) {
      const parts = path.split("/");
      for (let i = 1; i < parts.length; i++) {
        const folder = parts.slice(0, i).join("/");
        if (folder && !folders.has(folder)) {
          folders.add(folder);
          this.entries.push({ path: folder, folder: true });
        }
      }
      this.files.set(path, file);
      this.entries.push({ path, size: file.size, modified: seconds(file.lastModified) });
    }
  }
  async walk(path: string) {
    return JSON.stringify(this.entries.filter((e) => e.path === path || e.path.startsWith(path + "/")));
  }
  async meta(path: string) {
    return JSON.stringify(this.entries.find((e) => e.path === path) ?? null);
  }
  async read_at(path: string, offset: number, length: number) {
    const f = this.files.get(path);
    if (!f) throw new Error(`${path} is gone.`);
    return new Uint8Array(await f.slice(offset, offset + length).arrayBuffer());
  }
  make_dir = no;
  write_at = no;
  complete = no;
}

const crcTable = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n;
});
function crc32(crc: number, data: Uint8Array): number {
  crc = ~crc;
  for (let i = 0; i < data.length; i++) crc = crcTable[(crc ^ data[i]) & 255] ^ (crc >>> 8);
  return ~crc >>> 0;
}

/** Puts chunks that arrive out of order back in order, and hands long stretches to the browser. */
class Collector {
  private waiting = new Map<number, Uint8Array>();
  private parts: BlobPart[] = [];
  private loose = 0;
  size = 0;
  crc = 0;
  add(offset: number, data: Uint8Array) {
    this.waiting.set(offset, data);
    for (let d; (d = this.waiting.get(this.size)); ) {
      this.waiting.delete(this.size);
      this.crc = crc32(this.crc, d);
      this.size += d.length;
      this.parts.push(d as Uint8Array<ArrayBuffer>);
      if ((this.loose += d.length) > 16 << 20) {
        this.parts = [new Blob(this.parts)];
        this.loose = 0;
      }
    }
  }
  blob() {
    if (this.waiting.size) throw new Error("Part of the file is missing.");
    return new Blob(this.parts);
  }
}

export class Download implements PageFiles {
  private files = new Map<string, Collector>();
  private folders: string[] = [];
  private finished: [string, Collector][] = [];
  constructor(private folder: boolean) {}
  async meta(path: string) {
    return JSON.stringify(this.folders.includes(path) ? { path, folder: true } : null);
  }
  async make_dir(path: string) {
    this.folders.push(path);
  }
  async write_at(path: string, offset: number, data: Uint8Array) {
    let c = this.files.get(path);
    // An empty first piece may come without any write at all, see `complete`.
    if (!c || (offset === 0 && c.size)) this.files.set(path, (c = new Collector()));
    c.add(offset, data);
  }
  async complete(path: string) {
    this.finished.push([path, this.files.get(path) ?? new Collector()]);
    this.files.delete(path);
  }
  result(): Blob {
    return this.folder ? zip(this.folders, this.finished) : (this.finished[0]?.[1].blob() ?? new Blob());
  }
  walk = no;
  read_at = no;
}

/** A zip file without compression: most large files are compressed already. */
function zip(folders: string[], files: [string, Collector][]): Blob {
  const encoder = new TextEncoder();
  const parts: BlobPart[] = [];
  const directory: Uint8Array<ArrayBuffer>[] = [];
  let at = 0;
  const all = [...folders.map((f) => [f + "/", null] as const), ...files];
  if (all.length > 65535 || files.reduce((n, [, c]) => n + c.size, 0) > 0xf0000000)
    throw new Error("This folder is too large for a zip file. Save it to a folder instead, with Chrome or Edge.");
  for (const [path, c] of all) {
    const name = encoder.encode(path.replace(/^\/+/, ""));
    const fields = (v: DataView, o: number) => {
      v.setUint16(o, 20, true);
      v.setUint16(o + 2, 0x0800, true); // names are UTF-8
      v.setUint16(o + 8, 0x21, true); // 1 January 1980
      v.setUint32(o + 10, c?.crc ?? 0, true);
      v.setUint32(o + 14, c?.size ?? 0, true);
      v.setUint32(o + 18, c?.size ?? 0, true);
      v.setUint16(o + 22, name.length, true);
    };
    const local = new Uint8Array(30 + name.length);
    const v = new DataView(local.buffer);
    v.setUint32(0, 0x04034b50, true);
    fields(v, 4);
    local.set(name, 30);
    const central = new Uint8Array(46 + name.length);
    const w = new DataView(central.buffer);
    w.setUint32(0, 0x02014b50, true);
    w.setUint16(4, 20, true);
    fields(w, 6);
    w.setUint32(42, at, true);
    central.set(name, 46);
    directory.push(central);
    parts.push(local);
    if (c) parts.push(c.blob());
    at += local.length + (c?.size ?? 0);
  }
  const size = directory.reduce((n, d) => n + d.length, 0);
  const end = new Uint8Array(22);
  const v = new DataView(end.buffer);
  v.setUint32(0, 0x06054b50, true);
  v.setUint16(8, all.length, true);
  v.setUint16(10, all.length, true);
  v.setUint32(12, size, true);
  v.setUint32(16, at, true);
  return new Blob([...parts, ...directory, end], { type: "application/zip" });
}

export class Folder implements PageFiles {
  private open = new Map<string, Promise<FileSystemWritableFileStream>>();
  constructor(private root: FileSystemDirectoryHandle) {}
  private async parent(path: string, create: boolean): Promise<[FileSystemDirectoryHandle, string]> {
    const parts = path.split("/").filter(Boolean);
    let dir = this.root;
    for (const p of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(p, { create });
    return [dir, parts[parts.length - 1]];
  }
  async meta(path: string) {
    try {
      const [dir, name] = await this.parent(path, false);
      try {
        const f = await (await dir.getFileHandle(name)).getFile();
        return JSON.stringify({ path, size: f.size, modified: seconds(f.lastModified) });
      } catch (e) {
        if ((e as Error).name !== "TypeMismatchError") throw e;
        return JSON.stringify({ path, folder: true });
      }
    } catch {
      return "null";
    }
  }
  async make_dir(path: string) {
    const [dir, name] = await this.parent(path, true);
    await dir.getDirectoryHandle(name, { create: true });
  }
  private writer(path: string) {
    let w = this.open.get(path);
    if (!w) {
      w = this.parent(path, true).then(async ([dir, name]) => (await dir.getFileHandle(name, { create: true })).createWritable());
      this.open.set(path, w);
    }
    return w;
  }
  async write_at(path: string, offset: number, data: Uint8Array) {
    await (await this.writer(path)).write({ type: "write", position: offset, data: data as Uint8Array<ArrayBuffer> });
  }
  async complete(path: string) {
    // The browser swaps the finished file in here, so a broken transfer never leaves half a file.
    await (await this.writer(path)).close();
    this.open.delete(path);
  }
  async discard() {
    for (const w of this.open.values()) await w.then((w) => w.abort()).catch(() => {});
  }
  walk = no;
  read_at = no;
}
