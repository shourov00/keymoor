// The vault is always kept encrypted; its key is sealed with a password or with a key the browser never gives out.

export interface DeviceKey {
  key: CryptoKey;
  iv: Uint8Array<ArrayBuffer>;
  data: ArrayBuffer;
  /** When it stops being valid, in ms; 0 is never. */
  until: number;
}
export interface Saved {
  snapshot?: Uint8Array;
  /** The vault's key, sealed with the user's password. */
  password?: Uint8Array;
  device?: DeviceKey;
  lockAfter?: number;
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open("app", 1);
    r.onupgradeneeded = () => r.result.createObjectStore("vault");
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
const db = open();

async function run<T>(mode: IDBTransactionMode, work: (s: IDBObjectStore) => T): Promise<T> {
  const t = (await db).transaction("vault", mode, { durability: "strict" });
  const done = new Promise<void>((resolve, reject) => {
    t.oncomplete = () => resolve();
    t.onabort = t.onerror = () => reject(t.error ?? new Error("The browser could not save the vault."));
  });
  const r = work(t.objectStore("vault"));
  await done;
  return r;
}

export async function load(): Promise<Saved> {
  const names = ["snapshot", "password", "device", "lockAfter"] as const;
  const all = await run("readonly", (s) => names.map((n) => s.get(n)));
  return Object.fromEntries(names.map((n, i) => [n, all[i].result]));
}
/** Everything in one step; undefined removes. */
export async function store(values: Saved): Promise<void> {
  await run("readwrite", (s) => {
    for (const [k, v] of Object.entries(values)) v === undefined ? s.delete(k) : s.put(v, k);
  });
}
export async function clear(): Promise<void> {
  await run("readwrite", (s) => s.clear());
}

export async function sealForDevice(secret: Uint8Array, until: number): Promise<DeviceKey> {
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  return { key, iv, data: await crypto.subtle.encrypt({ name: "AES-GCM", iv }, key, secret as Uint8Array<ArrayBuffer>), until };
}
export async function openForDevice(d: DeviceKey): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: d.iv }, d.key, d.data));
}
