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

  *matching(catalog, query) {
    const term = normalize(query).toLowerCase();
    const excluded = new Set(this.#names.map(name => name.toLowerCase()));
    for (const name of catalog) {
      const key = name.toLowerCase();
      if (key.includes(term) && !excluded.has(key)) yield name;
    }
  }

  suggestions(catalog, query) {
    const result = [];
    for (const name of this.matching(catalog, query)) {
      result.push(name);
      if (result.length === 12) break;
    }
    return result;
  }

  #includes(name) {
    return this.#names.some(selected => selected.toLowerCase() === name.toLowerCase());
  }
}

export function createSkillPicker({input, addButton, chips, suggestions, createButton, onChange, removeLabel}) {
  let draft = new SkillSelection();
  let catalog = [];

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
    renderSuggestions();
  }

  function renderSuggestions() {
    const matches = draft.matching(catalog, input.value);
    suggestions.replaceChildren();
    suggestions.scrollTop = 0;
    function more() {
      for (let i = 0; i < 12; i++) {
        const next = matches.next();
        if (next.done) {
          suggestions.onscroll = null;
          return;
        }
        const choice = createButton(next.value, () => add(next.value));
        choice.onfocus = () => { if (choice === suggestions.lastElementChild) more(); };
        suggestions.append(choice);
      }
    }
    const onScroll = () => {
      if (suggestions.scrollTop + suggestions.clientHeight >= suggestions.scrollHeight - 20) more();
    };
    suggestions.onscroll = onScroll;
    more();
    // Short chips on wide screens may not fill the scroll area on the first pass.
    if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => {
      while (suggestions.onscroll === onScroll && suggestions.clientHeight && suggestions.clientHeight >= suggestions.scrollHeight) more();
    });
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
    reset(names, available) {
      draft = new SkillSelection(names);
      catalog = available;
      input.value = "";
      render();
    },
    commit() {
      add(input.value);
      return draft.names;
    }
  };
}
