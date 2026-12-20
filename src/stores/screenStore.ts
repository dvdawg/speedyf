/** Which full screen this window shows when no document tab is active: Home
 * or Projects.
 *
 * Window state, not a preference. The "Launch screen" setting only decides
 * where a new window starts; moving between the two screens never writes it,
 * so going to Projects once does not change what the next window opens on.
 * Only the Settings page changes the preference. */
import { createSignal } from 'solid-js';
import { settings, type LaunchScreen } from './settings';

const [screen, setScreen] = createSignal<LaunchScreen>(settings.launchScreen);

export { screen };

export function showScreen(next: LaunchScreen): void {
  setScreen(next);
}
