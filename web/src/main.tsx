import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/jetbrains-mono";
import "@xterm/xterm/css/xterm.css";
import "./ui/base.css";
import "./app/app.css";
import { Gate } from "./app/Gate";
import { HandBack } from "./screens/HandBack";

const handed = /^#google=([\w-]+)\.(.+)$/.exec(location.hash);
if (handed) history.replaceState(null, "", "/");
createRoot(document.getElementById("root")!).render(<StrictMode>{handed ? <HandBack secret={handed[1]} project={decodeURIComponent(handed[2])} /> : <Gate />}</StrictMode>);
