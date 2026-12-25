import type { SshKey } from "../core/types";
import { hub } from "../core/hub";
import { askInDialog, core } from "./core";
import { here } from "./here";

let busy: Promise<unknown> = Promise.resolve();
const dialog = askInDialog("Security key");

/** Has the plugged-in security key do something, and asks for a PIN and a touch where the system does not. */
function use<T>(what: "sign" | "make", body: { require_pin: boolean; [more: string]: unknown }): Promise<T | null> {
  const work = async () => {
    const never = new AbortController().signal;
    const asks = here.value.now?.usb === "asks";
    let pin: string | null = null;
    for (let ask = asks && body.require_pin, wrong = false; ; ) {
      if (ask) {
        pin = (await dialog({ ask: "pin", wrong }, never)) as string | null;
        if (!pin) return null;
      }
      const over = new AbortController();
      const cancelled = asks ? dialog({ ask: "touch" }, over.signal).then(() => null) : new Promise<null>(() => {});
      try {
        return await Promise.race([hub<T>(`here/usb/${what}`, { body: { ...body, pin } }), cancelled]);
      } catch (e) {
        const text = (e as Error).message;
        wrong = text.includes("PIN of the security key is wrong");
        ask = wrong || text.includes("needs its PIN");
        if (!asks || !ask) {
          if (text === "cancelled") return null;
          throw e;
        }
      } finally {
        over.abort();
      }
    }
  };
  // A key does one thing at a time.
  const mine = busy.then(work, work);
  busy = mine.catch(() => {});
  return mine;
}

const asker = core.asker;
core.asker = async (q, settled) => {
  if (q.ask !== "security_key") return asker(q, settled);
  if (!here.value.now?.usb) return { error: here.value.now ? "security keys cannot be used for SSH on this device" : "browsers do not let web pages use security keys for SSH" };
  return use("sign", q.request).catch((e) => ({ error: (e as Error).message }));
};

/** An SSH key inside the security key. Nothing if the user gave up. */
export async function makeUsbKey(ed25519: boolean, name: string, pin: boolean): Promise<Partial<SshKey> | null> {
  const application = "ssh:" + name.toLowerCase().replace(/[^a-z0-9]/g, "");
  const made = await use<{ point: number[]; handle: number[] }>("make", { ed25519, application, name, require_pin: pin });
  if (!made) return null;
  const k = await core.data<{ algorithm: string; public_key: string; private_key: string }>("security_key_file", { value: { ...made, application }, flag: pin, name });
  return { algorithm: k.algorithm, public_key: k.public_key, private_key: k.private_key, storage: "security_key", require_biometrics: pin };
}
