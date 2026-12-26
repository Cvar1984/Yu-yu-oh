// Plays whole games through the browser page only, without a browser:
// jsdom runs web/play/index.html with the built engine, and every random
// legal move is made by clicking what a person would tap. Fails if a move
// cannot be reached, if another one is played, or if a tile shows the
// picture of another card than the one it stands for. It sees no layout:
// tools/web_ui_check.js does the same in a real browser.
// Needs Node with jsdom (npm install jsdom) and the built page:
//   scripts/build-web.sh && node tools/web_dom_check.js [games] [first seed]
// DECKS=<dir> plays the decks of that folder in pairs instead of the shipped
// ones (ygo gen-decks); BOT=<name> picks the opponent (default random);
// WASM=<file> another build of the engine; DIST=<dir> another page folder;
// COVER=<file> lists the cards each game activated; AUTO=1 plays with
// Auto-advance on (its pauses cut short) and checks what it leaves to you.
const fs = require('fs'), path = require('path');
const { JSDOM, VirtualConsole } = require('jsdom');
const { TAPS } = require('./web_taps.js');
const root = path.join(__dirname, '..');
const dist = process.env.DIST || path.join(root, 'web/play/dist');
const games = Number(process.argv[2] || 2), seed0 = Number(process.argv[3] || 1);
const deckDir = process.env.DECKS;
const pool = deckDir ? fs.readdirSync(deckDir).filter((f) => f.endsWith('.json')).sort() : null;
const covered = {}, auto = !!process.env.AUTO, wins = [];

function answer(url) {
  const file = url.replace(/^https?:\/\/[^/]+\//, '');
  if (file === 'ygo.wasm' && process.env.WASM) return fs.readFileSync(process.env.WASM);
  if (pool && file === 'data/decks.json') return Buffer.from(JSON.stringify(pool));
  if (pool && file.startsWith('data/decks/')) return fs.readFileSync(path.join(deckDir, path.basename(file)));
  const p = path.join(dist, file);
  return fs.existsSync(p) ? fs.readFileSync(p) : null;
}

async function page() {
  const errors = [];
  const vc = new VirtualConsole();
  vc.on('jsdomError', (e) => errors.push(String(e.detail ?? e)));
  vc.on('error', (e) => errors.push(String(e)));
  const html = fs.readFileSync(process.env.PAGE || path.join(dist, 'index.html'), 'utf8');
  const dom = new JSDOM(html, {
    url: 'http://127.0.0.1/', runScripts: 'dangerously', pretendToBeVisual: true, virtualConsole: vc,
    beforeParse(w) {
      w.TextEncoder = TextEncoder; w.TextDecoder = TextDecoder;
      Object.defineProperty(w, 'crypto', { value: { getRandomValues: (a) => { for (let i = 0; i < a.length; i++) a[i] = (i * 37 + 11) & 255; return a; } } });
      w.fetch = async (u, o) => {
        if (o?.method === 'POST') { wins.push([u, o.body]); return { ok: true }; }
        const b = answer(String(u));
        const buf = b && b.buffer.slice(b.byteOffset, b.byteOffset + b.length);
        return { ok: !!b, status: b ? 200 : 404, text: async () => b.toString('utf8'), json: async () => JSON.parse(b.toString('utf8')), arrayBuffer: async () => buf };
      };
      w.localStorage.setItem('duel-table-av', JSON.stringify({ motion: false, music: false, sfx: false, auto }));
      if (auto) { const later = w.setTimeout.bind(w); w.setTimeout = (f, ms, ...rest) => later(f, Math.min(ms ?? 0, 4), ...rest); }
      w.matchMedia = () => ({ matches: true, addEventListener() {}, removeEventListener() {} });
    },
  });
  const w = dom.window;
  for (let i = 0; i < 600 && !w.document.getElementById('bot'); i++) await new Promise((r) => setTimeout(r, 50));
  if (!w.document.getElementById('bot')) throw new Error('the page did not start: ' + w.document.getElementById('main').textContent + errors.join('\n'));
  return { w, errors };
}

// The respond dialog is there exactly when a card answers what happened, and
// every card on the table that can be activated is green, no other one.
function checkGlow(w) {
  const wrong = w.eval(`(() => {
    const v = state.view, d = !!document.querySelector('.dialog.respond');
    if (v.result !== null || state.selected !== null) return null;
    if (d !== (responding(v) && v.asks.length > 0)) return d ? 'a respond dialog with nothing to ask' : 'no respond dialog';
    for (const el of document.querySelectorAll('.card[data-inst]')) {
      const can = canActivate(Number(el.dataset.inst));
      if (can !== el.classList.contains('ready')) return (can ? 'not green: ' : 'green: ') + el.textContent;
    }
    return null;
  })()`);
  if (wrong) throw new Error(wrong);
}

(async () => {
  let { w, errors } = await page();
  let won_games = 0, total = 0, cancels = 0, asked = 0, green = 0, passed = 0, held = 0; const kinds = {};
  for (let g = 0; g < games; g++) {
    const seed = seed0 + g;
    let rng = seed * 7919 + 17;
    const rand = (n) => { rng = (Math.imul(rng, 1103515245) + 12345) >>> 0; return (rng >>> 8) % n; };
    const decks = w.eval('JSON.stringify(legalDecks().map((d) => d.file))');
    const list = JSON.parse(decks);
    const mine = list[(2 * g + seed0) % list.length], theirs = list[(2 * g + 1 + seed0) % list.length];
    w.eval(`window.__played = []; if (!window.__play) { window.__play = play; play = (i) => { window.__played.push(i); window.__play(i); }; }
      startGame(${JSON.stringify({ deck: mine, bot_deck: theirs, bot: process.env.BOT || 'random', seed, first: seed % 2 ? 'me' : 'bot', choices: [] })});`);
    let step = 0, last = null;
    try {
      for (; step < 1500; step++) {
        if (auto) {
          for (let i = 0; w.eval('!!state.autoTimer'); i++) {
            if (i > 5000) throw new Error('Auto-advance never stops');
            // An open card stops the clock; closing it lets the duel go on.
            const card = held < 5 && w.eval('responding(state.view) && !state.view.asks.length') && w.document.querySelector('button.card.ready, .card.ready');
            if (card) {
              held++;
              const n = w.eval('window.__played.length');
              card.click();
              await new Promise((r) => setTimeout(r, 60));
              if (w.eval('window.__played.length') !== n) throw new Error('the duel went on while a card was open');
              w.eval('if (state.selected !== null) select(state.selected)');
            }
            if (w.eval('responding(state.view)')) passed++;
            const view = w.eval('state.view');
            while (w.eval('state.view') === view && w.eval('!!state.autoTimer')) await new Promise((r) => setTimeout(r, 5));
          }
          if (w.eval('state.view.result === null && responding(state.view) && !state.view.asks.length')) throw new Error('asked although no card answers what happened');
        }
        checkGlow(w);
        if (w.eval('responding(state.view)')) { if (w.eval('state.view.asks.length')) asked++; else green++; }
        const v = JSON.parse(w.eval('JSON.stringify({ a: state.view.actions, over: state.view.result, choice: state.view.choice, error: state.error })'));
        if (v.error) throw new Error('the engine stopped: ' + v.error);
        if (v.over !== null || !v.a.length) {
          await new Promise((r) => setTimeout(r, 60));
          const won = !!v.over?.startsWith('You win'), sent = wins.splice(0);
          if (sent.length !== (won ? 1 : 0)) throw new Error(`${sent.length} records saved after: ${v.over}`);
          if (won && (sent[0][0] !== 'win' || !/"Win":\{"winner":0/.test(sent[0][1].trim().split('\n').pop()))) throw new Error('not the record of a won duel');
          if (won && !w.document.getElementById('main').textContent.includes('Game saved.')) throw new Error('the page does not say the game was saved');
          won_games += won;
          break;
        }
        const text = w.document.getElementById('main').textContent;
        if (/undefined|\bNaN\b|\[object/.test(text)) throw new Error('broken text on the page: ' + text.match(/.{40}(undefined|NaN|\[object).{0,40}/s)?.[0]);
        if (v.choice && !w.document.querySelector('.choicehead .cwho')?.textContent.includes(v.choice.name)) throw new Error('a choice does not name its effect: ' + v.choice.name);
        for (const a of v.a) if (a.kind === 'choose' && !a.subject?.name && a.place !== 'the field') throw new Error('a card to choose cannot be seen: ' + a.text + ' for ' + v.choice?.name + ', ' + a.place);
        // Effects matter most here: half the time one of them, if there is any.
        const fx = v.a.filter((a) => a.kind === 'activate' || (a.targets.length && a.kind !== 'attack'));
        const a = fx.length && rand(2) ? fx[rand(fx.length)] : v.a[rand(v.a.length)];
        last = a; kinds[a.kind] = (kinds[a.kind] || 0) + 1;
        const before = w.eval('window.__played.length');
        w.eval('(' + TAPS + ')')(a);
        if (a.kind === 'activate') {
          let c = w.document.querySelector('[data-confirm]');
          if (!c) throw new Error('no confirm sheet: ' + a.text);
          // Cancel plays nothing and closes the sheet; then the move again.
          if (cancels < 5) {
            cancels++;
            w.document.getElementById('cancel-confirm').click();
            if (w.document.querySelector('[data-confirm]')) throw new Error('Cancel left the sheet open: ' + a.text);
            if (w.eval('window.__played.length') !== before) throw new Error('Cancel played a move: ' + a.text);
            w.eval('(' + TAPS + ')')(a);
            c = w.document.querySelector('[data-confirm]');
            if (!c) throw new Error('no confirm sheet after Cancel: ' + a.text);
          }
          if (Number(c.dataset.confirm) !== a.index) throw new Error('another move on the sheet: ' + a.text);
          (covered[a.subject?.id] ??= new Set()).add(a.effect);
          c.click();
        }
        const played = JSON.parse(w.eval('JSON.stringify(window.__played)'));
        if (played.length !== before + 1 || played[before] !== a.index) throw new Error(`move ${a.index} (${a.text}) was not played: ${JSON.stringify(played.slice(before))}`);
        if (errors.length) throw new Error(errors.join(' | '));
        total++;
      }
    } catch (e) {
      console.log(`FAIL game ${g + 1} (seed ${seed}, ${mine} against ${theirs}), step ${step}, ${last ? last.kind + ' "' + last.text + '"' : 'start'}: ${e.message}`);
      process.exitCode = 1; errors.length = 0;
      w.close(); ({ w, errors } = await page());
    }
  }
  // A saved duel goes on after a reload, but not in another build.
  const reload = async (build) => {
    await w.eval(`state.game = null; state.view = null; { const g = loadSaved(); g.build = ${build}; localStorage.setItem(STORE_KEY, JSON.stringify(g)); } boot()`);
    return JSON.parse(w.eval('JSON.stringify({ on: !!state.view, saved: !!loadSaved(), text: main.textContent })'));
  };
  const same = await reload('state.build'), other = await reload('"another build"');
  if (!same.on || !same.saved) { console.log('FAIL: a saved duel did not go on: ' + same.text.slice(0, 200)); process.exitCode = 1; }
  if (other.on || other.saved || !/game was updated/.test(other.text)) { console.log('FAIL: a duel of another build went on'); process.exitCode = 1; }
  console.log(`${games} games, ${won_games} won and saved, ${total} moves made on the page: ${JSON.stringify(kinds)}; cards activated: ${Object.keys(covered).length}; asked to respond ${asked} times, green only ${green}${auto ? `, passed by itself ${passed}, held open ${held}` : ''}`);
  if (process.env.COVER) fs.writeFileSync(process.env.COVER, JSON.stringify(Object.fromEntries(Object.entries(covered).map(([k, s]) => [k, [...s]]))));
  w.close();
})().catch((e) => { console.error('FAIL', e.stack); process.exit(1); });
