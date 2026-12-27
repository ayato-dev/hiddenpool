// Lives beside the page in a world of its own: the page sees neither it nor its names. Only
// looks at things; whatever is done to a page is done with the mouse and the keys.
(globalThis.hp ??= (() => {
  const LONG = 100;
  const LONG_TITLE = 300;
  // However its letters are written, this much still goes into one message.
  const LONG_TEXT = 5e6;
  const OPTIONS = 30;
  const numbers = new WeakMap();
  const elements = new Map();

  const ROLES = {
    a: (e) => (e.hasAttribute('href') ? 'link' : null),
    article: 'article',
    aside: 'complementary',
    button: 'button',
    dialog: 'dialog',
    footer: 'contentinfo',
    form: 'form',
    h1: 'heading',
    h2: 'heading',
    h3: 'heading',
    h4: 'heading',
    h5: 'heading',
    h6: 'heading',
    header: 'banner',
    img: (e) => (e.alt ? 'img' : null),
    input: (e) => INPUTS[e.type] ?? 'textbox',
    li: 'listitem',
    main: 'main',
    nav: 'navigation',
    ol: 'list',
    option: 'option',
    select: (e) => (e.multiple || e.size > 1 ? 'listbox' : 'combobox'),
    summary: 'button',
    table: 'table',
    td: 'cell',
    textarea: 'textbox',
    th: 'columnheader',
    tr: 'row',
    ul: 'list',
  };
  const INPUTS = {
    button: 'button',
    checkbox: 'checkbox',
    color: 'color',
    file: 'file',
    image: 'button',
    number: 'spinbutton',
    radio: 'radio',
    range: 'slider',
    reset: 'button',
    search: 'searchbox',
    submit: 'button',
  };
  const ACTIVE = new Set([
    'button', 'checkbox', 'color', 'combobox', 'file', 'gridcell', 'link', 'listbox', 'menuitem',
    'menuitemcheckbox', 'menuitemradio', 'option', 'radio', 'searchbox', 'slider', 'spinbutton',
    'switch', 'tab', 'textbox', 'treeitem',
  ]);
  const STRUCTURE = new Set([
    'alert', 'alertdialog', 'banner', 'complementary', 'contentinfo', 'dialog', 'form', 'heading',
    'main', 'menu', 'navigation', 'status', 'tablist',
  ]);
  const NAMED_BY_CONTENT = new Set([
    'alert', 'button', 'cell', 'checkbox', 'clickable', 'columnheader', 'gridcell', 'heading',
    'link', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'radio', 'status', 'switch',
    'tab', 'treeitem',
  ]);
  const SILENT = new Set(['script', 'style', 'noscript', 'template', 'head', 'svg']);

  // Half a letter, whether we have cut it or the page has, would spoil the whole answer.
  const cut = (text, most) =>
    (text.length > most ? `${text.slice(0, most)}…` : text).toWellFormed();
  const short = (text, most = LONG) => cut((text ?? '').replace(/\s+/g, ' ').trim(), most);
  const quoted = (text) => JSON.stringify(text);

  const role = (e) => {
    const given = e.getAttribute('role')?.trim().split(/\s+/)[0];
    if (given && given !== 'none' && given !== 'presentation') return given;
    const known = ROLES[e.localName];
    return typeof known === 'function' ? known(e) : (known ?? null);
  };

  const inside = (node) => {
    if (node.shadowRoot) return node.shadowRoot.childNodes;
    if (node.localName === 'slot') {
      const given = node.assignedNodes({ flatten: true });
      if (given.length > 0) return given;
    }
    return node.childNodes;
  };

  const words = (e) => {
    const text = short(e.innerText ?? e.textContent);
    if (text) return text;
    const picture = e.querySelector('[alt]:not([alt=""]), [aria-label], [title], svg title');
    if (!picture) return '';
    const { alt, title } = picture;
    return short(picture.getAttribute('aria-label') || alt || title || picture.textContent);
  };

  const name = (e, as) => {
    const root = e.getRootNode();
    const by = e.getAttribute('aria-labelledby');
    if (by) {
      const parts = by.split(/\s+/).map((id) => root.getElementById?.(id)?.textContent ?? '');
      const text = short(parts.join(' '));
      if (text) return text;
    }
    const given = short(e.getAttribute('aria-label'));
    if (given) return given;
    if (e.localName === 'input' && INPUTS[e.type] === 'button') {
      return short(e.value || e.alt || e.title || e.type);
    }
    const label = [...(e.labels ?? [])].map((label) => label.innerText).join(' ');
    const said = short(label || e.alt);
    if (said) return said;
    const text = NAMED_BY_CONTENT.has(as) ? words(e) : '';
    return text || short(e.title || e.placeholder || e.name);
  };

  const field = (e) => e.localName === 'textarea' || (e.localName === 'input' && !INPUTS[e.type])
    || ['search', 'number'].includes(e.type);
  const editable = (e) => field(e) || e.isContentEditable;
  const disabled = (e) => e.matches(':disabled') || e.getAttribute('aria-disabled') === 'true';

  // The options of a list a person can choose.
  const open_options = (list) =>
    [...list.options].filter((o) => !disabled(o) && !o.parentElement.disabled && !o.hidden);

  const focused = () => {
    let e = document.activeElement;
    while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement;
    return e;
  };

  // The window without its scrollbars.
  const room = () => {
    const { clientWidth, clientHeight } = document.scrollingElement ?? document.documentElement;
    return [Math.min(clientWidth, innerWidth), Math.min(clientHeight, innerHeight)];
  };

  const seen = (rect) => rect.bottom > 0 && rect.right > 0
    && rect.top < innerHeight && rect.left < innerWidth;

  // What lies on top at a point of the window, if it is not `e` or a part of it.
  const cover = (e, x, y) => {
    // Nothing is where a scrollbar is.
    let top = document.elementFromPoint(x, y) ?? document.documentElement;
    while (top?.shadowRoot) {
      const deeper = top.shadowRoot.elementFromPoint(x, y);
      if (!deeper || deeper === top) break;
      top = deeper;
    }
    for (let up = top; up; up = up.parentNode ?? up.host) {
      if (up === e) return null;
      if (up.localName === 'label' && up.control === e) return null;
    }
    return top;
  };

  // The biggest of the rectangles: a link may go over several lines.
  const box = (e) => {
    let best = null;
    for (const rect of e.getClientRects()) {
      if (!best || rect.width * rect.height > best.width * best.height) best = rect;
    }
    return best && best.width > 0 && best.height > 0 ? best : null;
  };

  const states = (e, as, rect) => {
    const told = [];
    const flag = (is, word) => is && told.push(word);
    const aria = (attribute) => e.getAttribute(`aria-${attribute}`);
    if (as === 'heading') told.push(`level=${aria('level') ?? e.localName[1] ?? 2}`);
    if (['checkbox', 'radio'].includes(e.type)) told.push(`checked=${e.checked}`);
    else if (aria('checked')) told.push(`checked=${aria('checked')}`);
    if (aria('expanded')) told.push(`expanded=${aria('expanded')}`);
    else if (e.localName === 'summary') told.push(`expanded=${e.parentElement?.open === true}`);
    flag(aria('selected') === 'true' || (e.localName === 'option' && e.selected), 'selected');
    flag(e.required || aria('required') === 'true', 'required');
    flag(e.readOnly, 'readonly');
    flag(disabled(e), 'disabled');
    flag(e === focused(), 'focused');
    if (e.type === 'password') told.push(e.value ? 'value=<hidden>' : 'value=""');
    else if (e.localName === 'select') {
      const chosen = [...e.selectedOptions].map((option) => short(option.label));
      const all = [...e.options].slice(0, OPTIONS).map((option) => short(option.label));
      told.push(`value=${quoted(chosen.join(', '))}`, `options=${quoted(all)}`);
      flag(e.options.length > OPTIONS, `and ${e.options.length - OPTIONS} more options`);
    } else if (field(e) || e.type === 'range') told.push(`value=${quoted(short(e.value))}`);
    if (!seen(rect)) told.push('offscreen');
    else {
      const [x, y] = [rect.x + rect.width / 2, rect.y + rect.height / 2];
      const is_inside = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
      flag(is_inside && cover(e, x, y), 'covered');
    }
    return told;
  };

  const find = (target) => {
    if (target.number === undefined) {
      const all = [...document.querySelectorAll(target.selector)];
      return all.find(box) ?? all[0] ?? null;
    }
    const e = elements.get(target.number);
    return e?.isConnected ? e : null;
  };

  const describe = (e) => {
    const as = role(e) ?? e.localName;
    return { role: as, name: name(e, NAMED_BY_CONTENT.has(as) ? as : 'clickable') };
  };

  // The element itself or whatever it sits in that can be scrolled.
  const scroller = (e) => {
    for (let up = e.parentElement; up; up = up.parentElement) {
      const { overflowY } = getComputedStyle(up);
      const can = up.scrollHeight > up.clientHeight + 1;
      if (can && (overflowY === 'auto' || overflowY === 'scroll')) return up;
    }
    return null;
  };

  return {
    // Every line is an element: its role, its name, its number and its state.
    snapshot({ full, limit, next }) {
      for (const [number, e] of elements) {
        if (!e.isConnected) elements.delete(number);
        // Nobody may have waited for the snapshot that gave it out.
        else next = Math.max(next, number + 1);
      }
      const lines = [];
      let is_cut = false;
      const say = (depth, text) => {
        if (lines.length >= limit) is_cut = true;
        else lines.push(`${'  '.repeat(depth)}- ${text}`);
        return depth + 1;
      };
      const walk = (node, depth, hand, is_named) => {
        if (is_cut) return;
        if (node.nodeType === Node.TEXT_NODE) {
          const text = full && !is_named ? short(node.data, 200) : '';
          if (text) say(depth, `text ${quoted(text)}`);
          return;
        }
        if (node.nodeType !== Node.ELEMENT_NODE || SILENT.has(node.localName)) return;
        const style = getComputedStyle(node);
        if (style.display === 'none') return;
        const points = style.cursor === 'pointer';
        const rect = style.visibility === 'visible' ? box(node) : null;
        if (rect) {
          let as = role(node);
          const is_active = ACTIVE.has(as) || (points && !hand)
            || (node.tabIndex >= 0 && node.localName !== 'iframe')
            || (node.isContentEditable && !node.parentElement?.isContentEditable);
          if (is_active && !ACTIVE.has(as)) {
            as = node.isContentEditable ? 'textbox' : (as ?? 'clickable');
          }
          const is_told = is_active ? as !== 'option' : STRUCTURE.has(as) || (full && as);
          if (is_told) {
            const parts = [as];
            const called = name(node, as);
            if (called) parts.push(quoted(called));
            if (is_active) {
              let number = numbers.get(node);
              if (number === undefined) {
                number = next++;
                numbers.set(node, number);
              }
              elements.set(number, node);
              parts.push(`e${number}`);
            }
            parts.push(...states(node, as, rect));
            depth = say(depth, parts.join(' '));
            is_named ||= NAMED_BY_CONTENT.has(as);
          }
        }
        if (node.localName === 'select') return;
        for (const child of inside(node)) walk(child, depth, hand || points, is_named);
      };
      walk(document.documentElement, 0, false, false);
      return { lines, next, is_cut, title: short(document.title, LONG_TITLE) };
    },

    // Where an element is, and how far it has to be scrolled to be seen.
    spot(target) {
      const e = find(target);
      if (!e) return null;
      const rect = box(e);
      const told = { ...describe(e), is_disabled: disabled(e), is_editable: editable(e) };
      if (!rect) return told;
      const { y, height } = rect;
      const [across, down] = room();
      // As much of it as the window shows.
      const [left, right] = [Math.max(rect.left, 0), Math.min(rect.right, across)];
      const [upper, lower] = [Math.max(rect.top, 0), Math.min(rect.bottom, down)];
      told.box = { x: left, y: upper, width: right - left, height: lower - upper };
      const around = scroller(e);
      const frame = around?.getBoundingClientRect();
      const top = Math.max(0, frame?.top ?? 0);
      const bottom = Math.min(down, frame?.bottom ?? down);
      const [middle, height_seen] = [y + height / 2, bottom - top];
      if (middle < top + 4 || middle > bottom - 4) {
        told.away = middle - (top + height_seen / 2);
        told.wheel = {
          x: frame ? Math.min(Math.max(frame.x + frame.width / 2, 1), across - 1) : across / 2,
          y: top + height_seen / 2,
        };
      } else if (right - left < 1) {
        told.away = 0;
      }
      return told;
    },

    // For what a wheel does not reach.
    show(target) {
      find(target)?.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    },

    // `null`: the point belongs to the element.
    cover(target, x, y) {
      const e = find(target);
      const top = e && cover(e, x, y);
      return top ? describe(top) : null;
    },

    has_focus(target) {
      const e = find(target);
      return !!e && e === focused();
    },

    focus(target) {
      find(target)?.focus();
    },

    value(target) {
      const e = find(target);
      return e ? (e.value ?? e.innerText) : null;
    },

    // How often to press the arrow for every wanted option of a list, from its first one.
    options(target, wanted) {
      const e = find(target);
      if (e?.localName !== 'select') return null;
      const open = open_options(e);
      const is = (option, text) => option.value === text || short(option.label) === short(text);
      return {
        is_multiple: e.multiple,
        steps: wanted.map((text) => open.findIndex((option) => is(option, text))),
      };
    },

    option_box(target, step) {
      const e = find(target);
      const open = open_options(e);
      open[step].scrollIntoView({ block: 'nearest', behavior: 'instant' });
      const { x, y, width, height } = open[step].getBoundingClientRect();
      return { x, y, width, height };
    },

    // What the option begins with, and how many of the others begin so.
    first_letter(target, step) {
      const first = (option) => [...option.label.trim().toLowerCase()][0] ?? '';
      const open = open_options(find(target));
      const letter = first(open[step]);
      return { letter, times: open.filter((option) => first(option) === letter).length };
    },

    is_chosen(target, step) {
      const e = find(target);
      return !!e && open_options(e)[step]?.selected === true;
    },

    chosen(target) {
      return [...(find(target)?.selectedOptions ?? [])].map((option) => short(option.label));
    },

    has_text(text) {
      return (document.body?.innerText ?? '').includes(text);
    },

    // Whether something the selector finds can be seen.
    is_seen(selector) {
      return [...document.querySelectorAll(selector)].some((e) => box(e)
        && getComputedStyle(e).visibility === 'visible');
    },

    view() {
      return {
        width: innerWidth,
        height: innerHeight,
        left: scrollX,
        top: scrollY,
        whole: document.documentElement?.scrollHeight ?? 0,
        title: short(document.title, LONG_TITLE),
        is_hidden: document.visibilityState === 'hidden',
        stage: document.readyState,
      };
    },

    text() {
      const start = document.querySelector('main, [role=main]') ?? document.querySelector('article')
        ?? document.body;
      const told = [];
      let line = '';
      const end = (gap) => {
        const text = line.replace(/[ \t\n\r]+/g, ' ').trim();
        line = '';
        if (text) told.push(text);
        if (gap && told.length > 0 && told.at(-1) !== '') told.push('');
      };
      const walk = (node) => {
        if (node.nodeType === Node.TEXT_NODE) {
          line += node.data;
          return;
        }
        if (node.nodeType !== Node.ELEMENT_NODE || SILENT.has(node.localName)) return;
        const style = getComputedStyle(node);
        if (style.display === 'none' || style.visibility === 'hidden') return;
        const tag = node.localName;
        const is_block = !style.display.startsWith('inline') && style.display !== 'contents';
        const is_cell = tag === 'td' || tag === 'th';
        if (tag === 'br') return end(false);
        if (tag === 'select') {
          line += ` ${[...node.selectedOptions].map((option) => short(option.label)).join(', ')} `;
          return;
        }
        if (tag === 'img') {
          if (node.alt) line += ` [${short(node.alt)}] `;
          return;
        }
        if (is_block && !is_cell) end(false);
        if (/^h[1-6]$/.test(tag)) line += `${'#'.repeat(Number(tag[1]))} `;
        if (tag === 'li') line += '- ';
        const before = line;
        for (const child of inside(node)) walk(child);
        if (tag === 'a' && node.href && line.length > before.length && line.startsWith(before)) {
          const text = short(line.slice(before.length));
          if (text) line = `${before}[${text}](${node.href})`;
        }
        if (is_cell) line += ' | ';
        else if (is_block) end(/^(p|h[1-6]|table|ul|ol|section|article)$/.test(tag));
      };
      if (start) walk(start);
      end(false);
      return cut(told.join('\n').trim(), LONG_TEXT);
    },

    // The element a frame sits in: where its page begins, in the window of the one around it.
    frame(e, is_wanted) {
      if (is_wanted) e.scrollIntoView({ block: 'nearest', behavior: 'instant' });
      const rect = box(e);
      const style = getComputedStyle(e);
      if (!rect || style.visibility !== 'visible') return null;
      return {
        x: rect.x + e.clientLeft + parseFloat(style.paddingLeft),
        y: rect.y + e.clientTop + parseFloat(style.paddingTop),
        width: rect.width,
        height: rect.height,
        name: short(e.title || e.name || e.getAttribute('aria-label')),
      };
    },
  };
})())
