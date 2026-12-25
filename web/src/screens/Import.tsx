import { FileDown, TriangleAlert } from "lucide-react";
import { useState } from "react";
import { android } from "../app/android";
import { attempt, closeDialog, core, pick, report, toast } from "../app/core";
import type { ImportSummary } from "../core/types";
import { product } from "../product";
import { Button, Dialog, Select } from "../ui";

const formats: [string, string, string][] = [
  ["ssh", "SSH config and keys", `${android ? "Choose the files of your .ssh folder: config, keys and known_hosts. They" : "Choose your .ssh folder. Its config, keys and known hosts"} are read in this ${product.here} and go nowhere else.`],
  ["csv", "CSV file", "With a header line naming the columns, such as name, address, port, username, group, tags."],
  ["putty", "PuTTY", "A registry export (.reg) of PuTTY’s sessions."],
  ["moba_xterm", "MobaXterm", "An exported sessions file (.mxtsessions) or MobaXterm.ini."],
  ["secure_crt", "SecureCRT", "An exported XML file."],
  ["known_hosts", "Known hosts", "A known_hosts file."],
];
export function ImportDialog() {
  const [format, set] = useState("ssh");
  const [found, setFound] = useState<ImportSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const choose = async (folder: boolean) => {
    const files = await pick({ folder, multiple: format === "ssh" });
    if (!files.length) return;
    setBusy(true);
    try {
      if (format === "ssh") {
        const map = new Map<string, Uint8Array>();
        for (const f of files) if (f.size < 1 << 20) map.set(f.webkitRelativePath ? f.webkitRelativePath.split("/").slice(1).join("/") : f.name, new Uint8Array(await f.arrayBuffer()));
        // One picked file is the config, whatever its name.
        if (files.length === 1 && !map.has("config")) map.set("config", [...map.values()][0]);
        setFound(await core.importSsh(map));
      } else setFound(await core.call("importPreview", "personal", format, new Uint8Array(await files[0].arrayBuffer())));
    } catch (e) {
      report(e);
    }
    setBusy(false);
  };
  const finish = async () => {
    await attempt(core.call("importFinish", "personal").then(() => toast("Imported", { kind: "ok" })));
    closeDialog();
  };
  const counts = found && ([["hosts", found.hosts.length], ["groups", found.groups], ["keys", found.keys], ["known hosts", found.known_hosts], ["port forwardings", found.rules]] as const).filter(([, n]) => n);
  return (
    <Dialog title="Import" onClose={closeDialog} foot={found ? <><Button onClick={() => setFound(null)}>Back</Button><Button kind="primary" disabled={!counts!.length} onClick={finish}>Import</Button></> : <><Button onClick={closeDialog}>Cancel</Button>{format === "ssh" && !android && <Button disabled={busy} onClick={() => choose(false)}>Only a config file</Button>}<Button kind="primary" icon={FileDown} disabled={busy} onClick={() => choose(format === "ssh")}>{format === "ssh" ? (android ? "Choose files" : "Choose folder") : "Choose file"}</Button></>}>
      {!found ? <Select label="From" hint={formats.find((f) => f[0] === format)![2]} value={format} onChange={set} options={formats.map(([v, l]) => [v, l])} /> : <>
        <p>{counts!.length ? `Found ${counts!.map(([n, c]) => `${c} ${c === 1 ? n.replace(/s$/, "") : n}`).join(", ")}.` : "Nothing new was found."}{found.already_there > 0 && ` ${found.already_there} are in your vault already.`}</p>
        {found.hosts.length > 0 && <ul className="list mono small soft" style={{ maxHeight: 220, overflow: "auto" }}>{found.hosts.map((h) => <li key={h}>{h}</li>)}</ul>}
        {found.warnings.length > 0 && <div className="note warn"><TriangleAlert size={16} aria-hidden /><div>{found.warnings.slice(0, 8).map((w) => <div key={w}>{w}</div>)}</div></div>}
      </>}
    </Dialog>
  );
}
