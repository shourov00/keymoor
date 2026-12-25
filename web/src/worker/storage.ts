// The vault is always kept encrypted; its key is sealed with a password or with a key the browser never gives out.

export interface DeviceKey {
  /** Missing if the app keeps it in the desktop's keyring, because this browser cannot. */
  key?: CryptoKey;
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

const uses: KeyUsage[] = ["encrypt", "decrypt"];
const seal = async (key: CryptoKey, secret: Uint8Array) => {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  return { iv, data: await crypto.subtle.encrypt({ name: "AES-GCM", iv }, key, secret as Uint8Array<ArrayBuffer>) };
};
const KEYRING = "/api/here/keyring";
let inKeyring: CryptoKey | undefined;
async function newInKeyring(): Promise<CryptoKey | undefined> {
  const raw = crypto.getRandomValues(new Uint8Array(32));
  const r = await fetch(KEYRING, { method: "PUT", body: raw }).catch(() => null);
  return r?.ok ? crypto.subtle.importKey("raw", raw, "AES-GCM", false, uses) : undefined;
}
async function fromKeyring(): Promise<CryptoKey> {
  // The page may still be signing in to the app's hub.
  for (let i = 0; ; i++) {
    const r = await fetch(KEYRING);
    if (r.ok) return crypto.subtle.importKey("raw", await r.arrayBuffer(), "AES-GCM", false, uses);
    if (r.status !== 401 || i > 40) throw new Error((await r.json().catch(() => null))?.error ?? "The key of the vault is not in the keyring of this computer.");
    await new Promise((go) => setTimeout(go, 250));
  }
}

/** Lets this device open the vault without its password. Undefined if it has no safe place for a key. */
export async function keepForDevice(secret: Uint8Array, until: number): Promise<DeviceKey | undefined> {
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, uses);
  let device: DeviceKey = { key, until, ...(await seal(key, secret)) };
  try {
    await store({ device });
    return device;
  } catch (e) {
    if ((e as Error)?.name !== "DataCloneError") throw e;
  }
  inKeyring ??= await newInKeyring();
  if (!inKeyring) return void (await store({ device: undefined }));
  device = { until, ...(await seal(inKeyring, secret)) };
  await store({ device });
  return device;
}
export async function openForDevice(d: DeviceKey): Promise<Uint8Array> {
  const key = d.key ?? (inKeyring = await fromKeyring());
  return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: d.iv }, key, d.data));
}
