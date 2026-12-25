// The Google sign-in window. Google's code runs only while signing in; the core keeps the result.
import { CoreError } from "../core/client";
import type { SyncStatus } from "../core/types";

const libraries = () => Promise.all([import("firebase/app"), import("firebase/auth")]);
/** Loaded ahead, because browsers only open a window right after a click. */
export const prepareGoogle = () => void libraries().catch(() => {});

export interface GoogleAccount { uid: string; email: string; token: string }

const reasons: Record<string, string> = {
  "auth/popup-blocked": "The browser blocked Google’s window. Allow pop-ups for this page and try again.",
  "auth/unauthorized-domain": `Add ${location.hostname} in the Firebase console under Authentication, Settings, Authorized domains.`,
  "auth/operation-not-allowed": "Switch on Google in the Firebase console under Authentication, Sign-in method.",
  "auth/configuration-not-found": "Switch on Google in the Firebase console under Authentication, Sign-in method.",
  "auth/network-request-failed": "Google cannot be reached.",
};
export async function signInWithGoogle(project: NonNullable<SyncStatus["project"]>): Promise<GoogleAccount> {
  const given = import.meta.env.MODE === "test" && (window as { testing?: { google?: GoogleAccount } }).testing?.google;
  if (given) return given;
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
    throw new CoreError("failed", reasons[code] ?? `Google sign-in did not work (${code || (e as Error).message}).`);
  } finally {
    void deleteApp(app);
  }
}
