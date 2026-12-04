export type Language = 'ru' | 'en';
export type Theme = 'light' | 'dark';
export type Page = 'home' | 'apps' | 'profiles' | 'settings' | 'about';
export type RuleAction = 'shape' | 'block' | 'bypass';

export interface Profile {
  name: string;
  latency_ms: number;
  jitter_ms: number;
  loss_percent: number;
  duplicate_percent: number;
  max_bytes_per_second: number;
}

export interface AppRule {
  app: string;
  action: RuleAction;
  profile: string;
  enabled: boolean;
}

export interface Settings {
  listen: string;
  profiles: Profile[];
  active_profile: string;
  rules: AppRule[];
  idle_timeout_secs: number;
  max_connections: number;
  interception_enabled: boolean;
}

export interface ShaperStats {
  inspected: number;
  shaped: number;
  dropped: number;
  delayed: number;
  duplicated: number;
  unknown_process: number;
}

export interface InterceptionStatus {
  supported: boolean;
  running: boolean;
  engine: string;
  elevated: boolean;
  requires_admin: boolean;
  driver_found: boolean;
  driver_path: string | null;
  message: string;
  message_en: string;
  stats: ShaperStats;
}

export interface PlatformStatus {
  platform: string;
  mode: string;
  detail: string;
  detail_en: string;
}

export interface Snapshot {
  settings: Settings;
  running: boolean;
  shaper: InterceptionStatus;
  platform: PlatformStatus;
  configError?: string | null;
}

export interface ProcessInfo {
  pid: number;
  name: string;
  executable_path?: string | null;
  has_active_tcp_connection: boolean;
}

export interface ProcessSnapshot {
  processes: ProcessInfo[];
  tcp_inspection_available: boolean;
  tcp_inspection_note?: string | null;
}

export interface DoctorReport {
  supported: boolean;
  elevated: boolean;
  driver_path: string | null;
  driver_loaded: boolean;
  driver_sys_found: boolean;
  can_open: boolean;
  message: string;
}

/** One row in the applications table: several processes collapsed by rule key. */
export interface AppGroup {
  key: string;
  name: string;
  path: string;
  pids: number[];
  connected: boolean;
}
