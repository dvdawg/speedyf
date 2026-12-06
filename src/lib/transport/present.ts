/** Typed transport to `src-tauri/src/present.rs`: which displays there are,
 * and putting this window and the projector window full screen on them. */
import { invoke } from '@tauri-apps/api/core';

export interface DisplayInfo {
  /** What the other calls take to name this display. */
  index: number;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  /** This window is on it now. */
  current: boolean;
}

export const presentApi = {
  displays: (): Promise<DisplayInfo[]> => invoke('present_displays'),
  /** Full screen here on `presenter` (or where the window is), the projector
   * window on `audience` (or none). Also rearranges a running presentation. */
  start: (presenter: number | null, audience: number | null): Promise<void> =>
    invoke('present_start', { presenter, audience }),
  stop: (): Promise<void> => invoke('present_stop'),
  /** Points at the top of this window's screen to keep clear: the notch. */
  safeTop: (): Promise<number> => invoke<number>('present_safe_top').catch(() => 0),
};
