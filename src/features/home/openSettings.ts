/** Settings is a page of Home, not a window of its own. Cmd+, (and the menu
 * item) asks Home for it and goes there from wherever the window is: a tab
 * stays open behind Home, and the Projects screen gives way to Home the way
 * the full-text hand-off does (fullTextHandoff.ts), which is also why the
 * request is queued first: flipping the screen mounts HomeScreen, and
 * HomeScreen reads the request as it mounts. */
import { goHome } from '../document/tabsController';
import { settings, updateSettings } from '../../stores/settings';
import { showHomePanel } from './HomeScreen';

export function openSettings(): void {
  showHomePanel('settings');
  if (settings.launchScreen !== 'home') updateSettings({ launchScreen: 'home' });
  goHome();
}
