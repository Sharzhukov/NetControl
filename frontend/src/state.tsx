import React from 'react';
import type { AppGroup, AppRule, Language, ProcessInfo, Profile, Snapshot } from './types';

export interface AppApi {
  snapshot: Snapshot | null;
  draft: Profile | null;
  setDraft: React.Dispatch<React.SetStateAction<Profile | null>>;
  /** 0..100 slider value derived from the draft latency. */
  quality: number;
  setQuality: (value: number) => void;
  language: Language;
  t: (ru: string, en: string) => string;
  busy: boolean;
  error: string;
  notice: string;
  setError: (value: string) => void;
  setNotice: (value: string) => void;
  /** Run a command, surface errors and apply the returned snapshot. */
  run: <T>(action: () => Promise<T>, success?: string) => Promise<void>;
  reload: () => Promise<void>;
}

export const AppContext = React.createContext<AppApi | null>(null);

export function useApp(): AppApi {
  const value = React.useContext(AppContext);
  if (!value) throw new Error('useApp must be used inside the NetControl shell');
  return value;
}

/** The slider maps 0 ms to 100% and 500 ms to 0%. */
export function qualityFromLatency(latency: number): number {
  return Math.max(0, Math.min(100, 100 - Math.round(latency / 5)));
}

export function latencyFromQuality(quality: number): number {
  return (100 - quality) * 5;
}

/** Same normalisation as `policy::normalize_app` in the Rust core. */
export function normalizeApp(value: string): string {
  return value.trim().replace(/\\/g, '/').toLowerCase();
}

/** Minimal `*`/`?` glob matcher, mirroring the core. */
export function globMatch(pattern: string, text: string): boolean {
  let p = 0;
  let t = 0;
  let star = -1;
  let mark = 0;
  while (t < text.length) {
    if (p < pattern.length && (pattern[p] === '?' || pattern[p] === text[t])) {
      p += 1;
      t += 1;
    } else if (p < pattern.length && pattern[p] === '*') {
      star = p;
      mark = t;
      p += 1;
    } else if (star >= 0) {
      p = star + 1;
      mark += 1;
      t = mark;
    } else {
      return false;
    }
  }
  while (p < pattern.length && pattern[p] === '*') p += 1;
  return p === pattern.length;
}

/** The rule key used when the user assigns a profile to a process. */
export function ruleKeyFor(process: ProcessInfo): string {
  const path = process.executable_path ?? '';
  const bundle = path.match(/^(.*?\.app)(?:\/|$)/i)?.[1];
  if (bundle) return `${bundle}/*`;
  return process.name || path;
}

export function findRule(rules: AppRule[], key: string): AppRule | undefined {
  const normalized = normalizeApp(key);
  return rules.find(
    rule => rule.enabled && globMatch(normalizeApp(rule.app), normalized),
  );
}

/** Collapse processes that share a rule key into one row. */
export function groupProcesses(processes: ProcessInfo[]): AppGroup[] {
  const groups = new Map<string, AppGroup>();
  for (const process of processes) {
    const key = ruleKeyFor(process);
    if (!key) continue;
    const existing = groups.get(key);
    if (existing) {
      existing.pids.push(process.pid);
      existing.connected ||= process.has_active_tcp_connection;
      continue;
    }
    groups.set(key, {
      key,
      name: process.name.replace(/\.exe$/i, ''),
      path: process.executable_path ?? '',
      pids: [process.pid],
      connected: process.has_active_tcp_connection,
    });
  }
  return [...groups.values()].sort((left, right) =>
    left.name.toLowerCase().localeCompare(right.name.toLowerCase()),
  );
}
