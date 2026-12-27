/** The app whose window this page is in: "windows", "linux" or "android". Nothing in a browser. */
export const shellApp = /Keymoor\/(\w+)/.exec(navigator.userAgent)?.[1] ?? (globalThis as { keymoor?: { app: string } }).keymoor?.app ?? null;
/** The name is also in `index.html` and `app.webmanifest`. `here` is what people see this page in. */
export const product = { name: "Keymoor", here: shellApp ? "app" : "browser" };
const { MODE, VITE_FIREBASE_PROJECT: project, VITE_FIREBASE_KEY: key, VITE_FIREBASE_SHARED: shared } = import.meta.env;
const testing = MODE === "test" ? (globalThis as { keymoor?: { firebase?: { project_id: string; api_key: string } } }).keymoor?.firebase : undefined;
/** Used unless another project is named. Tests name their own. */
export const firebase = testing ?? (MODE !== "test" && project && key ? { project_id: project as string, api_key: key as string } : null);
/** Whether this is the project that everybody with this build syncs through. */
export const isShared = (id?: string) => !!firebase && !!(testing ?? shared) && id === firebase.project_id;
