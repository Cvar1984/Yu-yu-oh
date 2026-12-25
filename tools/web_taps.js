// How a person makes a move on the browser page, for web_ui_check.js (a real
// browser) and web_dom_check.js (jsdom).

// Runs inside the page: makes move `a` by tapping, checking the pictures.
const TAPS = `(a) => {
  const $ = (sel) => document.querySelector(sel);
  const need = (el, what) => { if (!el) throw new Error(what); return el; };
  const picture = (el, inst, what) => {
    const c = cardInfo(inst) ?? locate(inst)?.card;
    const src = el.querySelector('img')?.getAttribute('src');
    const id = src?.match(/images\\/\\w+\\/(\\d+)\\.jpg$/)?.[1] ?? Object.entries(state.images.online).find(([, u]) => u.includes(src))?.[0];
    // A Token has no picture anywhere: its name stands for it.
    if (c?.name && (src || imageFor(c, 'small')) && Number(id) !== c.id) throw new Error(what + ': shows card ' + id + ' instead of ' + c.name + ' (' + c.id + ')');
    if (c?.name && !el.textContent.includes(c.name)) throw new Error(what + ': does not name ' + c.name);
    return el;
  };
  const showCard = (inst) => {
    if (!$('[data-inst="' + inst + '"]')) {
      for (const [side, key] of [[state.view.you, 'you'], [state.view.opponent, 'opponent']]) {
        if (side.graveyard.concat(side.banished).some((c) => c.instance === inst)) $('[data-pile="' + key + '"]').click();
      }
    }
    return $('[data-inst="' + inst + '"]');
  };
  // Picks the cards the open aim dialog asks for, in the order given.
  const pick = (cards) => {
    for (const t of cards) {
      if (!state.aim) break;
      picture(need($('.dialog [data-target="' + t + '"]'), 'no tile for ' + t + ': ' + a.text), t, 'target tile').click();
    }
  };
  const aim = () => {
    const stages = [a.targets, a.costs];
    for (const cards of stages) {
      if (!state.aim || !cards.length) continue;
      if (state.aim.costs !== (cards === a.costs)) continue;
      pick(cards);
      if (state.aim && state.aim.costs === (cards === a.costs)) need($('#aim-done'), 'no Done button: ' + a.text).click();
    }
    if (!state.confirm && state.variants) need($('#menu [data-move="' + a.index + '"]'), 'no variant: ' + a.text).click();
  };
  const act = state.view.actions[a.index];
  if (a.kind === 'answer') return need($('.dialog [data-move="' + a.index + '"]'), 'no answer button: ' + a.text).click();
  if (a.kind === 'declare') {
    const q = need($('#declare-q'), 'no name field');
    q.value = a.subject.name; q.dispatchEvent(new Event('input'));
    const el = need($('#declare-list [data-move="' + a.index + '"]'), 'no name tile: ' + a.text);
    if (!el.textContent.includes(a.subject.name)) throw new Error('the name tile does not name ' + a.subject.name);
    return el.click();
  }
  if (a.card === null) return need($('.bar [data-move="' + a.index + '"]') ?? $('.dialog [data-move="' + a.index + '"]'), 'no bar button: ' + a.text).click();
  if (a.kind === 'choose') return picture(need($('.dialog [data-move="' + a.index + '"]'), 'no tile: ' + a.text), a.card, 'choice tile').click();
  if (state.view.triggers) {
    const items = triggerItems();
    const i = items.findIndex((it) => it.move?.index === a.index || it.aim?.some((m) => m.index === a.index));
    const el = picture(need($(items[i].move ? '.dialog [data-move="' + a.index + '"]' : '[data-trigger="' + i + '"]'), 'no trigger tile: ' + a.text), a.card, 'trigger tile');
    el.click(); aim(); return;
  }
  const el = need(showCard(a.card), 'card not shown: ' + a.text);
  if (!el.classList.contains('can')) throw new Error('card does not glow: ' + a.text);
  el.click();
  const direct = $('#menu [data-move="' + a.index + '"]');
  if (direct) return direct.click();
  const i = menuItems(a.card).findIndex((it) => it.aim?.some((m) => m.index === a.index));
  need($('#menu [data-aim="' + i + '"]'), 'not in the menu: ' + a.text).click();
  aim();
}`;

module.exports = { TAPS };
