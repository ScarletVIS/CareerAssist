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

  suggestions(catalog, query) {
    const term = normalize(query).toLowerCase();
    return catalog.filter(name => name.toLowerCase().includes(term) && !this.#includes(name)).slice(0, 12);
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
    suggestions.replaceChildren();
    for (const name of draft.suggestions(catalog, input.value)) {
      suggestions.append(createButton(name, () => add(name)));
    }
  }

  function add(value) {
    if (!normalize(value)) return;
    draft.add(value);
    input.value = "";
    onChange();
    render();
  }

  input.oninput = render;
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
