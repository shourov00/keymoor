// The Google sign-in window. Google's code runs only while signing in; the core keeps the result.
import { CoreError } from "../core/client";
import { hub } from "../core/hub";
import { isShared, shellApp } from "../product";
import { confirm, overlay } from "./core";
import type { SyncStatus } from "../core/types";

const libraries = () => Promise.all([import("firebase/app"), import("firebase/auth")]);
/** Loaded ahead, because browsers only open a window right after a click. */
export const prepareGoogle = () => void libraries().catch(() => {});

export interface GoogleAccount { uid: string; email: string; token: string }

const reasons: Record<string, string> = {
  "auth/popup-blocked": "The browser blocked Google’s window. Allow pop-ups for this page and try again.",
  "auth/network-request-failed": "Google cannot be reached.",
};
const ownReasons: Record<string, string> = {
  "auth/unauthorized-domain": `Add ${location.hostname} in the Firebase console under Authentication, Settings, Authorized domains.`,
  "auth/operation-not-allowed": "Switch on Google in the Firebase console under Authentication, Sign-in method.",
  "auth/configuration-not-found": "Switch on Google in the Firebase console under Authentication, Sign-in method.",
};
type Project = NonNullable<SyncStatus["project"]>;
type Answer = { account: GoogleAccount } | { error: string };

/** In the window of an app Google refuses to sign anybody in, so the user's browser does it and hands the result back. */
async function inTheBrowser(project: Project): Promise<GoogleAccount> {
  const { secret } = await hub<{ secret: string }>("handoff", { method: "POST" });
  const { api_key, auth_domain, project_id } = project;
  const page = `${location.origin}/#google=${secret}.${encodeURIComponent(JSON.stringify({ api_key, auth_domain, project_id }))}`;
  let waiting = true;
  const ask = (): Promise<void> => {
    window.open(page);
    return confirm({ title: "Go on in your browser", text: "It has opened a page where you sign in with Google. This window goes on by itself afterwards.", action: "Open the page again" }).then((again) => {
      if (waiting && again) return ask();
      waiting = false;
    });
  };
  void ask();
  try {
    for (const end = Date.now() + 590_000; waiting && Date.now() < end; ) {
      await new Promise((r) => setTimeout(r, 1000));
      const a = await hub<Answer | null>("handoff");
      if (a && "error" in a) throw new CoreError("failed", a.error);
      if (a) return a.account;
    }
    throw waiting ? new CoreError("failed", "The browser did not finish signing in. Try again.") : new CoreError("cancelled", "");
  } finally {
    if (waiting) {
      waiting = false;
      overlay.set({ confirm: null });
    }
  }
}
export async function handBack(secret: string, answer: Answer) {
  await hub("handoff/answer", { method: "POST", body: { secret, answer } });
}

export async function signInWithGoogle(project: Project, here = false): Promise<GoogleAccount> {
  const given = import.meta.env.MODE === "test" && (window as { testing?: { google?: GoogleAccount } }).testing?.google;
  if (given) return given;
  if (shellApp && !here) return inTheBrowser(project);
  const [{ deleteApp, initializeApp }, { browserPopupRedirectResolver, GoogleAuthProvider, inMemoryPersistence, initializeAuth, signInWithPopup }] = await libraries();
  const app = initializeApp({ apiKey: project.api_key, authDomain: project.auth_domain, projectId: project.project_id }, `sign-in-${Date.now()}`);
  try {
    const auth = initializeAuth(app, { persistence: inMemoryPersistence, popupRedirectResolver: browserPopupRedirectResolver });
    const provider = new GoogleAuthProvider();
    provider.setCustomParameters({ prompt: "select_account" });
    const { user } = await signInWithPopup(auth, provider);
    return { uid: user.uid, email: user.email ?? "", token: user.refreshToken };
  } catch (e) {
    const code = (e as { code?: string }).code ?? "";
    if (code === "auth/popup-closed-by-user" || code === "auth/cancelled-popup-request") throw new CoreError("cancelled", "cancelled");
    const known = reasons[code] ?? (isShared(project.project_id) ? undefined : ownReasons[code]);
    throw new CoreError("failed", known ?? `Google sign-in did not work (${code || (e as Error).message}).`);
  } finally {
    void deleteApp(app);
  }
}
