import {selectPageSize} from "./paged-select.mjs";

// Keep the scroll range of the whole list, rendering at most one page.
// The picker uses two columns of chips and the autocomplete uses one column.
export function skillWindow(container, columns, rowHeight, create) {
  let first = -1, length = -1;
  const pageRows = selectPageSize / columns;
  function draw(items) {
    const rows = Math.ceil(items.length / columns);
    const top = Math.floor(container.scrollTop / rowHeight);
    const start = Math.max(0, Math.min(rows - pageRows, top - 2)) * columns;
    if (first === start && items.length === length) return;
    const focused = container.ownerDocument?.activeElement;
    const offset = focused ? Array.from(container.children).indexOf(focused) : -1;
    const focusIndex = first + offset;
    first = start;
    length = items.length;
    const visible = items.slice(start, start + selectPageSize).map((name, i) => {
      const node = create(name, start + i);
      node.title = name;
      if (start && i < columns) node.style.marginTop = start / columns * rowHeight + "px";
      if (i >= selectPageSize - columns && rows > start / columns + pageRows) {
        node.style.marginBottom = (rows - start / columns - pageRows) * rowHeight + "px";
      }
      return node;
    });
    container.replaceChildren(...visible);
    if (offset >= 0) visible[focusIndex - first]?.focus({preventScroll: true});
  }
  function reveal(items, index) {
    const top = Math.floor(index / columns) * rowHeight;
    if (top < container.scrollTop) container.scrollTop = top;
    else if (top + rowHeight > container.scrollTop + container.clientHeight) {
      container.scrollTop = top + rowHeight - container.clientHeight;
    }
    draw(items);
    return container.children[index - first];
  }
  return {draw, reveal, at: index => container.children[index - first]};
}

// Draft selection for one open editor. SQLite owns persistent skill identities.
const normalize = value => value.trim().replace(/\s+/g, " ");

export class SkillSelection {
  #names;

  constructor(names = []) {
    this.#names = [...names];
  }

  get names() {
    return [...this.#names];
  }

  add(value) {
    const name = normalize(value);
    if (!name) return;
    if (!this.#includes(name)) this.#names.push(name);
  }

  remove(name) {
    this.#names = this.#names.filter(selected => selected !== name);
  }

  #includes(name) {
    return this.#names.some(selected => selected.toLowerCase() === name.toLowerCase());
  }
}

// One cursor belongs to one draft and one search. Concurrent scroll events
// share the same request. A failed read leaves the cursor available for retry.
export function skillPages(invoke, query, excluded, profileOnly = false) {
  const items = [];
  let before = null, more = true, pending;
  return {
    items,
    get more() { return more; },
    load() {
      if (!more) return;
      return pending ??= invoke("skill_options", {query, excluded, profileOnly, before})
        .then(page => {
          items.push(...page.items);
          before = page.before;
          more = before != null;
        })
        .finally(() => { pending = null; });
    },
  };
}

export function createSkillPicker({input, addButton, chips, suggestions, createButton, onChange, removeLabel}) {
  let draft = new SkillSelection();
  let invoke, catalog;

  function render() {
    chips.replaceChildren();
    for (const name of draft.names) {
      const chip = createButton(name + " ×", () => {
        draft.remove(name);
        render();
      });
      chip.setAttribute("aria-label", removeLabel(name));
      chips.append(chip);
    }
    return renderSuggestions();
  }

  function renderSuggestions() {
    const page = catalog = skillPages(invoke, input.value, draft.names);
    suggestions.replaceChildren();
    suggestions.scrollTop = 0;
    const {items} = page;
    const list = skillWindow(suggestions, 2, 32, (name, index) => {
      const choice = createButton(name, () => add(name));
      choice.onkeydown = async event => {
        const step = {ArrowLeft: -1, ArrowRight: 1, ArrowUp: -2, ArrowDown: 2}[event.key];
        if (!step) return;
        event.preventDefault();
        const next = index + step;
        if (next >= items.length) await more();
        if (catalog !== page) return;
        if (items[next]) list.reveal(items, next).focus();
      };
      return choice;
    });
    let retry;
    async function more() {
      if (catalog !== page || !page.more || retry) return;
      try {
        await page.load();
        if (catalog === page) list.draw(items);
      } catch (error) {
        if (catalog !== page || retry) return;
        retry = createButton(input.lang === "en" || input.ownerDocument?.documentElement?.lang === "en"
          ? "Retry suggestions" : "Загрузить подсказки ещё раз", () => {
          retry.remove();
          retry = null;
          return more();
        });
        retry.title = String(error);
        suggestions.append(retry);
      }
    }
    suggestions.onscroll = () => {
      if (retry) return;
      list.draw(items);
      if (suggestions.scrollTop + suggestions.clientHeight >= suggestions.scrollHeight - 32) return more();
    };
    return more();
  }

  function add(value) {
    if (!normalize(value)) return;
    draft.add(value);
    input.value = "";
    onChange();
    render();
  }

  input.oninput = renderSuggestions;
  input.onpaste = event => {
    const pasted = event.clipboardData?.getData("text/plain");
    if (!pasted || !/[\r\n]/.test(pasted)) return;
    event.preventDefault();
    const start = input.selectionStart ?? input.value.length;
    const end = input.selectionEnd ?? start;
    const value = input.value.slice(0, start) + pasted + input.value.slice(end);
    for (const line of value.split(/\r\n|[\r\n]/)) draft.add(line);
    input.value = "";
    onChange();
    render();
  };
  input.onkeydown = event => {
    if (event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      add(input.value);
    }
  };
  addButton.onclick = () => { add(input.value); input.focus(); };

  return {
    get names() { return draft.names; },
    reset(names, request) {
      draft = new SkillSelection(names);
      invoke = request;
      input.value = "";
      return render();
    },
    commit() {
      add(input.value);
      return draft.names;
    }
  };
}
