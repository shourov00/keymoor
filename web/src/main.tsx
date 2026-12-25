import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/jetbrains-mono";
import "@xterm/xterm/css/xterm.css";
import "./ui/base.css";
import "./app/app.css";
import { Gate } from "./app/Gate";

createRoot(document.getElementById("root")!).render(<StrictMode><Gate /></StrictMode>);
