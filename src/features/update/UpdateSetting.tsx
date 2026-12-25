/** Check for Updates on the Settings page: the menu item's action (and its
 * title, which follows the job), in the window itself, with a line on what
 * it does or why this copy can't. Progress and output stay in the update
 * panel the button opens. Under it, the automatic check, for a copy that
 * can update. */
import { Show } from 'solid-js';
import { settings, updateSettings } from '../../stores/settings';
import { checkForUpdates, openUpdatePanel, setAutoCheck, updateState } from './updateStore';
import { menuTitle, settingText } from './updateText';
import './update.css';

export default function UpdateSetting() {
  const supported = () => updateState.status?.supported ?? false;
  const kind = () => updateState.status?.phase.kind;
  /** Filled only when there is something to act on, like the other rows'
   * buttons otherwise. */
  const pressing = () => kind() === 'available' || kind() === 'ready';
  return (
    <>
      <div class="home-setting update-setting">
        <div class="home-setting-text">
          <span class="home-setting-title">Updates</span>
          <span class="home-setting-desc">{settingText(updateState.status)}</span>
        </div>
        <div class="update-setting-actions">
          <Show when={kind() === 'failed'}>
            <button type="button" class="secondary-btn" onClick={() => openUpdatePanel()}>
              Details...
            </button>
          </Show>
          <button
            type="button"
            class={pressing() ? 'primary-btn' : 'secondary-btn'}
            disabled={!supported()}
            onClick={() => checkForUpdates()}
          >
            {menuTitle(updateState.status)}
          </button>
        </div>
      </div>

      <Show when={supported()}>
        <div class="home-setting home-setting-sub">
          <label class="home-setting-text" for="setting-auto-check-updates">
            <span class="home-setting-title">Check for updates automatically</span>
            <span class="home-setting-desc">
              Ask GitHub for new commits at launch and every six hours. When there are some, SpeedyF
              pulls and builds them in the background and says in the status bar when the update is
              ready to restart into. Off by default.
            </span>
          </label>
          <input
            id="setting-auto-check-updates"
            type="checkbox"
            checked={settings.autoCheckUpdates}
            onInput={(e) => {
              updateSettings({ autoCheckUpdates: e.currentTarget.checked });
              setAutoCheck(e.currentTarget.checked);
            }}
          />
        </div>
      </Show>
    </>
  );
}
