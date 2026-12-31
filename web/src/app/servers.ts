// Nothing runs on a server unless its page is on the screen.
import type { InspectorLink } from "../core/client";
import type { LogPlaces, LogSource, Sample, ServerFacts } from "../core/types";
import { askInDialog, core, find, report, title, toast } from "./core";
import { go, place } from "./sessions";
import { Store } from "./store";

export type DashTab = "overview" | "containers" | "logs" | "web" | "logins" | "services" | "security";
export const dash = new Store<{ host: string | null; tab: DashTab; source: LogSource | null }>({ host: null, tab: "overview", source: null });

export interface ServerView {
  state: "connecting" | "live" | "ended";
  problem: string;
  facts: ServerFacts | null;
  /** The last hour. `at` is this device's clock, in unix seconds. */
  samples: { at: number; s: Sample }[];
  root: boolean;
  places: LogPlaces | null;
}
const HOUR = 3600;
export const SECONDS = 3;

export class Server {
  readonly view = new Store<ServerView>({ state: "connecting", problem: "", facts: null, samples: [], root: false, places: null });
  private opening: Promise<InspectorLink> | null = null;
  /** What a page read the last time, to show it at once when the page is opened again. */
  readonly remembered = new Map<string, unknown>();
  /** Told how far the monitor's program got while it is being put there. */
  sent: ((s: [number, number]) => void) | null = null;
  private wanted = false;
  private idle = 0;
  private tries = 0;
  constructor(readonly host: string) {}

  get name() {
    const h = find("host", this.host);
    return h ? title(h.value) : "";
  }
  link(): Promise<InspectorLink> {
    return (this.opening ??= core
      .inspect(
        this.host,
        {
          facts: (facts) => this.view.set({ facts }),
          sent: (s) => this.sent?.(s),
          sample: (s) => {
            const at = Date.now() / 1000;
            this.tries = 0;
            this.view.set((v) => ({ state: "live", problem: "", samples: [...v.samples.filter((x) => at - x.at < HOUR), { at, s }] }));
          },
          ended: (problem) => {
            this.view.set({ state: "ended", problem: problem ?? "" });
            void this.opening?.then((l) => l.sampleAgain());
            // A lost connection comes back by itself; other problems wait for the user.
            if (this.wanted && this.view.value.samples.length && this.tries < 6) setTimeout(() => this.wanted && this.view.value.state === "ended" && this.watch(), 2000 * 2 ** this.tries++);
          },
        },
        askInDialog(`Dashboard of ${this.name}`),
      )
      .catch((e) => {
        this.opening = null;
        throw e;
      }));
  }
  watch() {
    this.wanted = true;
    clearTimeout(this.idle);
    if (this.view.value.state === "ended") this.view.set({ state: "connecting" });
    this.link().then(async (l) => { if (this.wanted) await l.sample(SECONDS); }).catch((e) => this.view.set({ state: "ended", problem: (e as Error).message }));
  }
  /** Nobody looks any more. The connection is kept for a while. */
  rest() {
    this.wanted = false;
    void this.opening?.then(async (l) => { if (!this.wanted) await l.sample(null); }).catch(() => {});
    clearTimeout(this.idle);
    this.idle = window.setTimeout(() => this.close(), 5 * 60_000);
  }
  close() {
    this.wanted = false;
    void this.opening?.then((l) => l.close()).catch(() => {});
    this.opening = null;
    this.view.set({ state: "ended", problem: "", root: false, places: null });
  }
  async setRoot(on: boolean): Promise<boolean> {
    try {
      await (await this.link()).root(on);
      this.view.set({ root: on, places: null });
      if (on) toast("Reading as administrator until you leave this server", { kind: "ok" });
      return true;
    } catch (e) {
      report(e);
      return false;
    }
  }
  async findLogs() {
    const places = await (await this.link()).logs();
    this.view.set({ places });
    return places;
  }
}
const servers = new Map<string, Server>();
export function server(host: string): Server {
  let s = servers.get(host);
  if (!s) servers.set(host, (s = new Server(host)));
  return s;
}
core.on("vault", (v: { state: string }) => v.state === "open" || (servers.forEach((s) => s.close()), servers.clear()));

export function showDashboard(host: string, tab: DashTab = "overview", source: LogSource | null = null) {
  dash.set({ host, tab, source });
  if (place.value.view !== "section" || place.value.section !== "dashboard") go("dashboard");
}
