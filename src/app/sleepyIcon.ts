/** SleepyF's easter egg: while SleepyF is on, the app icon is the orbital
 * tucked into bed; when it goes off, the usual icon comes back.
 *
 * Every window follows it. On macOS the icon is the app's, so one window
 * would do and the rest repeat it harmlessly; elsewhere each window carries
 * its own icon in the taskbar. */
import { createEffect } from 'solid-js';
import { sleepyActive } from '../stores/settings';
import { desktop } from '../lib/transport/desktop';

/** Call from a window's root component. Says nothing until SleepyF first
 * comes on, so a launch with it off leaves the icon alone. */
export function followSleepyIcon(): void {
  let shown = false;
  createEffect(() => {
    const on = sleepyActive();
    if (on === shown) return;
    shown = on;
    void desktop.setSleepyIcon(on);
  });
}
