/** Also in `index.html` and `app.webmanifest`. */
export const product = { name: "Kodescape Shell" };
const { MODE, VITE_FIREBASE_PROJECT: project, VITE_FIREBASE_KEY: key } = import.meta.env;
/** Used unless another project is named. Tests name their own. */
export const firebase = MODE !== "test" && project && key ? { project_id: project as string, api_key: key as string } : null;
