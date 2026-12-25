/** The app whose window this page is in: "windows", "linux" or "android". Nothing in a browser. */
export const shellApp = /KodescapeShell\/(\w+)/.exec(navigator.userAgent)?.[1] ?? (globalThis as { kodescape?: { app: string } }).kodescape?.app ?? null;
/** The name is also in `index.html` and `app.webmanifest`. `here` is what people see this page in. */
export const product = { name: "Kodescape Shell", here: shellApp ? "app" : "browser" };
const { MODE, VITE_FIREBASE_PROJECT: project, VITE_FIREBASE_KEY: key } = import.meta.env;
/** Used unless another project is named. Tests name their own. */
export const firebase = MODE !== "test" && project && key ? { project_id: project as string, api_key: key as string } : null;
