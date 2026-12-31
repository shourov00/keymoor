export type Kind =
  | "host" | "group" | "identity" | "key" | "snippet" | "snippet_folder" | "port_rule" | "known_host"
  | "workspace" | "theme" | "setting" | "session_log" | "log_chunk" | "cloud_account" | "credential_override";

export type Protocol = "ssh" | "mosh" | "telnet" | "serial" | "local";

/** What a host has itself or inherits from its group. Null means inherited. */
export interface Settings {
  protocol: Protocol | null;
  port: number | null;
  identity_id: string | null;
  username: string | null;
  password: string | null;
  key_id: string | null;
  jump_host_ids: string[] | null;
  proxy_kind: "socks5" | "http" | null;
  proxy_host: string | null;
  proxy_port: number | null;
  proxy_username: string | null;
  proxy_password: string | null;
  agent_forwarding: boolean | null;
  agent_key_ids: string[] | null;
  env: { name: string; value: string }[] | null;
  startup_snippet_id: string | null;
  startup_command: string | null;
  tmux_session: string | null;
  mosh_command: string | null;
  mosh_ports: string | null;
  agent_command: string | null;
  telnet_port: number | null;
  telnet_username: string | null;
  telnet_password: string | null;
  sftp_path: string | null;
  keepalive_secs: number | null;
  connect_timeout_secs: number | null;
  auto_reconnect: boolean | null;
  post_quantum: boolean | null;
  legacy_algorithms: boolean | null;
  compression: boolean | null;
  detect_os: boolean | null;
  shell_integration: boolean | null;
  record_sessions: boolean | null;
  term_type: string | null;
  charset: string | null;
  theme_id: string | null;
  font_name: string | null;
  font_size: number | null;
  cursor_style: "block" | "bar" | "underline" | null;
  color_tag: string | null;
}
export interface Host extends Settings {
  label: string;
  address: string;
  group_id: string | null;
  tags: string[];
  notes: string;
  favorite: boolean;
  icon: string | null;
  sort_order: number;
  serial_device: string | null;
  serial: SerialSettings | null;
}
export interface SerialSettings { baud_rate: number; data_bits: number; stop_bits: number; parity: "none" | "odd" | "even"; flow_control: "none" | "software" | "hardware" }
export interface PortRule {
  label: string;
  kind: "local" | "remote" | "dynamic";
  host_id: string;
  bind_address: string;
  bind_port: number;
  target_host: string;
  target_port: number;
  auto_start: boolean;
}
export type ForwardState =
  | { type: "connecting" }
  | { type: "active"; port: number }
  | { type: "waiting"; reason: string; seconds: number }
  | { type: "stopped"; reason: string | null };
export interface TunnelStats { open: number; total: number; sent: number; received: number }
export interface CloudAccount {
  label: string;
  provider: "aws" | "digital_ocean" | "azure";
  region: string;
  client_id: string;
  secret: string | null;
  tenant_id: string;
  subscription_id: string;
  use_private_ip: boolean;
  group_id: string | null;
}
export interface Group extends Settings {
  label: string;
  parent_id: string | null;
  icon: string | null;
  sort_order: number;
}
export interface Identity { label: string; username: string; password: string | null; key_id: string | null }
export interface SshKey {
  label: string;
  algorithm: string;
  public_key: string;
  /** Only when one key is asked for by id. */
  private_key?: string | null;
  passphrase?: string | null;
  /** Only in lists. */
  has_private?: boolean;
  has_passphrase?: boolean;
  certificate: string | null;
  storage: "vault" | "secure_enclave" | "security_key";
  require_biometrics?: boolean;
}
export interface Snippet {
  label: string;
  script: string;
  folder_id: string | null;
  tags: string[];
  target_host_ids: string[];
  paste_only: boolean;
  sort_order: number;
}
export interface SnippetFolder { label: string; sort_order: number }
export interface KnownHost { address: string; algorithm: string; public_key: string; fingerprint: string }
export interface Workspace {
  label: string;
  panes: { host_id: string | null; title: string; working_directory: string | null; command: string | null }[];
  layout: string;
  broadcast: boolean;
  focus_mode: boolean;
}
export interface Theme {
  name: string;
  is_dark: boolean;
  foreground: string;
  background: string;
  cursor: string;
  selection: string;
  ansi: string[];
}
export type RiskKind = "telnet" | "same_password" | "old_algorithms" | "weak_key" | "agent_forwarding" | "password_login" | "unused_key";
export interface RiskItem {
  kind: "host" | "group" | "identity" | "key";
  vault_id: string;
  id: string;
  title: string;
}
export interface Risk {
  kind: RiskKind;
  items: RiskItem[];
}
export interface LeakReport {
  checked: number;
  leaked: { items: RiskItem[]; times: number }[];
}
export interface SessionLog {
  host_id: string | null;
  title: string;
  started_at: number;
  ended_at: number;
  device: string;
  device_name: string;
  protocol: string | null;
  username: string | null;
  byte_count: number;
  first_chunk: number;
  chunk_count: number;
  bookmarked: boolean;
  comment: string;
  columns: number;
  rows: number;
}
export interface Values {
  host: Host;
  group: Group;
  identity: Identity;
  key: SshKey;
  snippet: Snippet;
  snippet_folder: SnippetFolder;
  known_host: KnownHost;
  port_rule: PortRule;
  cloud_account: CloudAccount;
  workspace: Workspace;
  theme: Theme;
  session_log: SessionLog;
}
export interface Entry<T> { vault: string; id: string; value: T }

export type SessionState =
  | { type: "connecting"; attempt: number }
  | { type: "connected" }
  | { type: "unreachable" }
  | { type: "waiting"; reason: string; seconds: number; attempt: number }
  | { type: "ended"; code: number | null; signal: string | null }
  | { type: "failed"; reason: string }
  | { type: "closed" };

export type ShellEvent =
  | { type: "title" | "directory"; value: string }
  | { type: "prompt_start" | "prompt_end" | "status_query" }
  | { type: "command_start"; value: string | null }
  | { type: "command_end"; value: number | null }
  | { type: "notification"; value: { title: string; body: string } }
  | { type: "status"; value: { state: "idle" | "working" | "blocked" | "done" | "error" | "clear"; app: string; message: string; progress: number | null } }
  | { type: "progress"; value: number | null };

export interface HostKeyInfo {
  address: string;
  port: number;
  algorithm: string;
  fingerprint: string;
  public_key: string;
  status: { type: "new" } | { type: "changed"; known_fingerprints: string[] };
}
export interface ConflictInfo {
  path: string;
  source_size: number;
  source_modified: number | null;
  existing_size: number;
  existing_modified: number | null;
}
export type Question =
  | { ask: "host_key"; info: HostKeyInfo }
  | { ask: "username"; host: string }
  | { ask: "password"; user: string; host: string; failed: boolean }
  | { ask: "passphrase"; key: string; failed: boolean }
  | { ask: "questions"; name: string; instructions: string; prompts: { text: string; echo: boolean }[] }
  | { ask: "conflict"; info: ConflictInfo }
  | { ask: "security_key"; request: { application: string; key_handle: number[]; data: number[]; require_pin: boolean } }
  | { ask: "pin"; wrong: boolean }
  | { ask: "touch" };

export interface FileEntry {
  name: string;
  path: string;
  kind: "file" | "directory" | "symlink" | "other";
  size: number;
  modified: number | null;
  mode: number | null;
  uid: number | null;
  gid: number | null;
  owner: string | null;
  group: string | null;
  link_target: string | null;
  links_to_directory: boolean;
}
export interface Progress {
  current: string;
  files_done: number;
  files_total: number;
  bytes_done: number;
  bytes_total: number;
  speed: number;
}
export interface TransferReport { files: number; bytes: number; skipped: number; failed: { path: string; reason: string }[] }
export type Conflict = "ask" | "overwrite" | "if_newer" | "keep_both" | "skip";

export interface Suggestion { kind: string; title: string; detail: string; erase: number; insert: string }
export interface HighlightRule { name: string; pattern: string; color: string; ignore_case: boolean; enabled: boolean }
export interface KeyInfo { algorithm: string; public_key: string; private_key: string; fingerprint: string; comment: string }
export interface ImportSource { name: string; hint: string }
export interface ExportTarget { format: string; name: string; hint: string }
export interface ImportSummary {
  apps: string[];
  /** Passwords are missing: the other program protects them with one of its own. */
  locked: boolean;
  hosts: string[];
  groups: number;
  keys: number;
  identities: number;
  snippets: number;
  rules: number;
  known_hosts: number;
  already_there: number;
  warnings: string[];
}

export interface TerminalOptions {
  host_id: string;
  cols: number;
  rows: number;
  command?: string;
  directory?: string;
  startup?: string;
  plain?: boolean;
}

export interface VaultStatus {
  state: "loading" | "new" | "locked" | "open" | "busy" | "broken";
  /** Whether a password protects the vault on this browser. */
  password: boolean;
  /** Minutes without use until it locks; 0 is never. */
  lockAfter: number;
  /** Why it is broken. */
  problem?: string;
}

export interface SyncStatus {
  phase: "off" | "working" | "ready" | "offline" | "locked" | "signed_out" | "failed";
  problem: string | null;
  /** Unix seconds. */
  last: number | null;
  project: { project_id: string; api_key: string; auth_domain: string } | null;
  uid: string;
  email: string;
  /** Devices asking to be let in. */
  waiting: { id: string; label: string; at: number }[];
}
/** One sign-in to the Google account, also a past one. Times are unix seconds. */
export interface FirebaseSession {
  id: string;
  about: { label: string; system: string; app: string };
  began: number;
  seen: number;
  ended: number | null;
  /** The device that ended it, if that was another one. */
  ended_by: string | null;
  /** It was told to erase itself, and has done so. */
  erase: boolean;
  erased: boolean;
  is_this_device: boolean;
  /** It has a key of the vault, not only the Google account. */
  opens_vault: boolean;
}
export interface KeyHolder { id: string; label: string; kind: "keychain" | "recovery_key" | "passphrase" | "device" | "member"; is_this_device: boolean }

// As in core/crates/insight. Times are unix seconds, sizes bytes.

export interface ServerFacts { host: string; system: string; kernel: string; machine: string; processor: string; virtualization: string; addresses: string[]; user: string; utc_offset: number; needs_restart: boolean }
export interface Process { pid: number; name: string; command: string; user: string; cpu: number; memory: number; threads: number; age: number }
export interface Volume { mount: string; device: string; kind: string; total: number; used: number; available: number; files_used: number | null }
export interface Sample {
  uptime: number;
  cpu: { used: number; programs: number; system: number; waiting: number; stolen: number };
  cores: number[];
  load: number[];
  memory: { total: number; used: number; cached: number; swap_total: number; swap_used: number };
  received: number;
  sent: number;
  interfaces: { name: string; received: number; sent: number; total_received: number; total_sent: number }[];
  disk_read: number;
  disk_written: number;
  disk_busy: number;
  volumes: Volume[];
  processes: Process[];
  process_count: number;
  connections: number;
  logged_in: string[];
}
export type LogSource = { type: "journal" } | { type: "kernel" } | { type: "service"; name: string } | { type: "file"; path: string } | { type: "container"; name: string } | { type: "containers"; names: string[] };
export interface LogPlace { source: LogSource; size: number | null; modified: number | null; readable: boolean; web: boolean }
export interface LogPlaces { places: LogPlace[]; incomplete: boolean }
export type LogLevel = "error" | "warning" | "info" | "debug";
/** `text` is false for numbers, truth values and lists, which are written as JSON. */
export interface LogField { key: string; value: string; text: boolean }
export interface LogLine { at: number | null; level: LogLevel; program: string | null; text: string; fields: LogField[]; container: string | null; stream: "out" | "err" | null }
export interface Count { name: string; count: number }
export interface PageUse { path: string; count: number; errors: number; bytes: number; typical: number | null; slow: number | null }
export interface WebReport {
  from: number; to: number; step: number; cut_off: boolean; lines: number; strange: number; requests: number; visitors: number; bytes: number;
  client_errors: number; server_errors: number; robots: number; timed: boolean; typical: number | null; slow: number | null;
  buckets: { at: number; fine: number; client_errors: number; server_errors: number; bytes: number; slow: number | null }[];
  pages: PageUse[]; slowest: PageUse[]; broken: PageUse[]; missing: Count[]; addresses: Count[]; statuses: Count[]; browsers: Count[]; referrers: Count[]; hosts: Count[];
}
export interface LoginReport {
  from: number; to: number; step: number; failed: number; accepted: number; buckets: { at: number; failed: number; accepted: number }[];
  addresses: Count[]; address_count: number; users: Count[]; logins: { at: number; user: string; address: string; method: string }[];
}
export interface Service { name: string; description: string; state: string; detail: string; enabled: boolean | null }
export interface Container { id: string; name: string; image: string; state: string; status: string; ports: string; project: string; cpu: number | null; memory: string }
export interface ContainerUse {
  id: string; name: string; image: string; state: string; status: string; health: "healthy" | "unhealthy" | "starting" | null; ports: string; project: string; service: string; created: number | null;
  cpu: number | null; memory: number | null; memory_limit: number | null; received: number | null; sent: number | null; read: number | null; written: number | null;
}
export interface ContainerHost { engine: string; version: string; cpus: number; memory: number; containers: ContainerUse[]; closed: boolean }
export interface OpenPort { protocol: string; address: string; port: number; program: string; public: boolean }
export interface Inventory { services: Service[]; has_services: boolean; containers: Container[]; has_containers: boolean; containers_closed: boolean; ports: OpenPort[] }
/** `problem` says why the monitor cannot be put on this server. */
export interface HubOnServer { processor: string; problem: string | null; build: string | null; port: number | null; running: boolean }
export interface HubAccess { port: number; key: string }
export interface MachineOffer { name: string; system: string; user: string; sshd: number; key: string; host_keys: string[] }
/** A machine that is reached through a server; `port` is on that server. Times are unix seconds. */
export interface LinkedMachine { id: string; name: string; system: string; user: string; port: number; added: number; online: boolean; since: number | null; seen: number | null }
/** Waits for approval. The machine shows the same `code`. */
export interface AskingMachine { id: string; code: string; offer: MachineOffer }
export interface LinkedMachines { problem: string | null; ready: boolean; outdated: boolean; machines: LinkedMachine[]; asking: AskingMachine[] }
export interface MachineHost { server_id: string; port: number; host_id: string }
export interface MachineInvitation { id: string; unix: string; windows: string }
export type PowerAction = "start" | "stop" | "restart";
export interface Account { name: string; uid: number; shell: string; admin: boolean; no_password: boolean }
export interface AllowedKey { user: string; kind: string; bits: number; fingerprint: string; comment: string }
export interface SecurityFacts {
  complete: boolean; from: string; ssh: Record<string, string>; accounts: Account[]; keys: AllowedKey[]; files: { path: string; hash: string }[];
  firewall: string; guard: string; blocked: { address: string; by: string }[]; updates: number | null; security_updates: number | null; auto_updates: boolean | null;
  needs_restart: boolean; ports: OpenPort[]; containers: { name: string; privileged: boolean; host_network: boolean; socket: boolean }[]; preload: string[];
}
export type Level = "danger" | "warning" | "notice" | "fine";
export type Fix = "keys_only" | "guard" | "auto_updates";
export interface Finding { id: string; level: Level; title: string; text: string; fix: Fix | null }
/** The Wazuh agent as one server has it. `known` is false when only an administrator may read the rest. */
export interface WazuhAgent { installed: boolean; known: boolean; server: boolean; version: string; manager: string; running: boolean; status: string; heard: string }
export interface SecurityLook { facts: SecurityFacts; findings: Finding[]; wazuh: WazuhAgent }
