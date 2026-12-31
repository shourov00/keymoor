/** What the Android app offers its page; see android/src/…/Bridge.java. */
export interface Bridge {
  saveStart(name: string, type: string): boolean;
  savePart(base64: string): boolean;
  saveEnd(good: boolean): boolean;
  clipboard(): string;
  open(terminals: number): void;
  look(light: boolean): void;
  textSize(): number;
  install(path: string): string;
}
export const android = (window as { keymoorAndroid?: Bridge }).keymoorAndroid;

if (android) {
  const size = () => { document.documentElement.style.fontSize = `${16 * android.textSize()}px`; };
  size();
  addEventListener("textsize", size);
}

/** The window of an Android app cannot download, so the file goes over in pieces. */
export async function saveInDownloads(app: Bridge, blob: Blob, name: string): Promise<boolean> {
  const piece = 3 << 18;
  if (!app.saveStart(name, blob.type)) return false;
  for (let at = 0; at < blob.size; at += piece) {
    const b = new Uint8Array(await blob.slice(at, at + piece).arrayBuffer());
    if (!app.savePart(btoa(Array.from(b, (c) => String.fromCharCode(c)).join("")))) return false;
  }
  return app.saveEnd(true);
}
