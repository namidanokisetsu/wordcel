// Run as a Vite entry in the pinned Chibipop Windows UI checkout.
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import css from './popup.css?raw';
import type { PopupShowPayload } from './lib/popup-types';

const query = new URLSearchParams(location.search);
const custom = !query.has('default');
const fixture = query.get('word') ?? '日本';
const words: Record<string, [string, string, string[]]> = {
  '日本': ['にほん', 'Japanese fixture', ['Japan']],
  run: ['', 'English fixture', ['To move swiftly.', 'To operate.']],
  kitap: ['', 'Turkish fixture', ['Ciltli veya ciltsiz eser.', 'Herhangi bir konuda yazılmış eser.']],
};
const [reading, source, glosses] = words[fixture];
const actions: string[] = [];
const state: PopupShowPayload = {
  placement_id: 1, depth: 0, scroll: 0, layout_mode: 'compact',
  monitor: { x: 0, y: 0, w: 960, h: 720 }, anchor: { x: 60, y: 80, w: 20, h: 20 },
  max_width_pct: 50, max_height_pct: 75, avoid_anchor: true, opacity: 1,
  theme_name: custom ? 'custom' : 'dark', theme_css_vars: {}, font_name: '',
  exclude_from_capture: false, show_back: true, side_panel: false, side_panel_definitions: false,
  anki_enabled: true, anki_status: 'ready', actions_enabled: true, selection: null,
  presentation: {
    top: { expression: fixture, written: fixture, reading, pos: [], inflections: [],
      freq: null, pitch: [], blocks: [{ dict_id: 1, dict_name: source, entries: [{
        entry_id: 1, entry_index: 0, tags: [], coverage: '', glosses, glosses_html: [],
      }] }] },
    collapsed: [], sentence: null, surface: fixture,
  },
};

mockWindows('popup');
mockIPC((cmd, args) => {
  if (cmd === 'get_popup_initial_state') return { show: state, assets: { css, html: '', js: '' } };
  if (cmd === 'popup_action') actions.push((args as { action: string }).action);
}, { shouldMockEvents: true });

async function check() {
  const placed = new Promise<void>(resolve => {
    const observer = new MutationObserver(() => {
      if (document.querySelector('.gloss-plain-list li')) {
        observer.disconnect();
        resolve();
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
  });
  await import('./popup-main');
  await placed;
  const get = (selector: string) => {
    const el = document.querySelector<HTMLElement>(selector);
    if (!el) throw Error(selector);
    return el;
  };
  const assert = (ok: boolean, message: string) => { if (!ok) throw Error(message); };
  assert(get('.headword').textContent?.trim() === fixture, 'headword');
  assert(get('.dict-label').textContent === source, 'source');
  assert([...document.querySelectorAll('li')].map(el => el.textContent).join('|') === glosses.join('|'), 'senses');
  if (reading) assert(get('.reading').textContent?.trim() === reading, 'reading');
  if (custom) {
    assert(getComputedStyle(get('.popup')).backgroundColor === 'rgb(0, 0, 0)', 'background');
    assert(getComputedStyle(get('.body')).fontSize === '15px', 'definition font');
    assert(getComputedStyle(get('ol')).paddingInlineStart === '0px', 'indent');
    assert((getComputedStyle(get('li')).listStyleType === 'none') === (glosses.length === 1), 'numbering');
    assert(get('.popup-action-bar').getBoundingClientRect().top >= get('.body').getBoundingClientRect().bottom, 'footer');
  }
  for (const [selector, action] of [
    ['[title="Back"]', 'back'], ['[title="Copy term"]', 'copy_term'],
    ['.anki-ready', 'anki_add'], ['[title="Dismiss"]', 'dismiss'],
  ]) {
    get(selector).click();
    assert(actions.includes(action), action);
  }
  if (fixture === '日本') {
    get('.kanji-btn').click();
    assert(actions.includes('drill_down'), 'kanji');
  }
  document.documentElement.dataset.result = 'pass';
}

check().catch(error => { document.documentElement.dataset.result = String(error); });
