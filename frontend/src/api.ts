import { invoke } from '@tauri-apps/api/core';
import type { AppRule, DoctorReport, ProcessSnapshot, Profile, Snapshot } from './types';

/**
 * Every mutating command returns a fresh snapshot, so the UI never has to
 * guess the resulting state.
 */
export const api = {
  snapshot: () => invoke<Snapshot>('get_app_snapshot'),
  processes: () => invoke<ProcessSnapshot>('list_processes'),

  startProxy: (profileName: string) => invoke<Snapshot>('start_proxy', { profileName }),
  stopProxy: () => invoke<Snapshot>('stop_proxy'),

  startInterception: () => invoke<Snapshot>('start_interception'),
  stopInterception: () => invoke<Snapshot>('stop_interception'),

  createProfile: () => invoke<Snapshot>('create_profile'),
  saveProfile: (profile: Profile) => invoke<Snapshot>('save_profile', { profile }),
  selectProfile: (profileName: string) => invoke<Snapshot>('select_profile', { profileName }),
  renameProfile: (from: string, to: string) => invoke<Snapshot>('rename_profile', { from, to }),
  deleteProfile: (profileName: string) => invoke<Snapshot>('delete_profile', { profileName }),

  upsertRule: (rule: AppRule) => invoke<Snapshot>('upsert_rule', { rule }),
  deleteRule: (app: string) => invoke<Snapshot>('delete_rule', { app }),

  resetConfig: () => invoke<Snapshot>('reset_config'),
  doctor: () => invoke<DoctorReport>('run_doctor'),
  relaunchElevated: () => invoke<void>('relaunch_elevated'),
};
