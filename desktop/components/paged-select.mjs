// Keep a native select (and its change listeners) as the form value. Large
// collections use one selected option and a window of visible search results.
export const selectPageSize = 20;
const controls = new WeakMap();
let nextId = 0;

function option([value, text, disabled, language]) {
  const node = document.createElement("option");
  node.value = String(value);
  node.textContent = text;
  node.disabled = Boolean(disabled);
  if (language) node.lang = language;
  return node;
}

function searchKey(text) {
  return text.normalize("NFKC").toLowerCase().trim().replace(/\s+/gu, " ");
}

export function selectField(select) {
  return controls.get(select)?.input ?? select;
}

export function focusSelect(select, options) {
  selectField(select)?.focus(options);
}

export function setSelectValue(select, value, label) {
  const control = controls.get(select);
  if (control) control.setValue(String(value ?? ""), label);
  else select.value = String(value ?? "");
}

export function setSelectDisabled(select, disabled) {
  select.disabled = disabled;
  const control = controls.get(select);
  if (control) {
    if (disabled) control.close();
    control.input.disabled = disabled;
  }
}

export function setSelectOptions(select, entries, {lang = "ru", label, value = select.value, source} = {}) {
  const previous = controls.get(select);
  const focused = previous ? document.activeElement === previous.input : document.activeElement === select;
  if (previous) {
    previous.close();
    previous.root.remove();
    select.hidden = false;
    select.required = previous.input.required;
    controls.delete(select);
  }
  const chosen = entries.find(row => String(row[0]) === String(value)) ?? entries[0];
  const small = !source && entries.length <= selectPageSize;
  if (!chosen || !select.before) {
    select.replaceChildren(...(small ? entries : chosen ? [chosen] : []).map(option));
    select.value = String(chosen?.[0] ?? "");
    if (focused) select.focus();
    return select;
  }

  const root = document.createElement("span");
  root.className = "paged-select";
  const input = document.createElement("input");
  input.type = "text";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.disabled = select.disabled;
  input.required = select.required;
  input.readOnly = (small && !input.required) || Boolean(source?.readOnly);
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-autocomplete", input.readOnly ? "none" : "list");
  input.setAttribute("aria-label", label || select.getAttribute("aria-label") || select.labels?.[0]?.textContent || "");
  const hint = select.getAttribute("aria-describedby");
  if (hint) input.setAttribute("aria-describedby", hint);
  const popup = document.createElement("span");
  popup.className = "paged-select-popup";
  popup.hidden = true;
  popup.id = "paged-select-" + ++nextId;
  popup.setAttribute("role", "listbox");
  input.setAttribute("aria-controls", popup.id);
  const list = document.createElement("span");
  list.className = "paged-select-list";
  popup.append(list);
  const status = document.createElement("span");
  status.setAttribute("role", "status");
  status.className = "paged-select-feedback";
  if (source) popup.append(status);
  root.append(input, popup);
  select.before(root);
  select.hidden = true;
  select.required = false;
  let hasAllOptions = false;
  let matches = entries, current, bounds, active = -1, first = -1, rowHeight = 36;
  let query = "", before, more = false, loading = false, failed = false, revision = 0;
  const id = index => popup.id + "-" + index;

  function closeOutside(event) {
    if (root.contains(event.target)) return;
    const position = input.getBoundingClientRect();
    if (!input.isConnected || position.top !== bounds.top || position.left !== bounds.left) close();
  }

  function close() {
    revision++;
    if (popup.hidePopover && !popup.hidden) {
      window.removeEventListener("scroll", closeOutside, true);
      window.removeEventListener("resize", close);
      if (popup.isConnected) popup.hidePopover();
    }
    popup.hidden = true;
    input.setAttribute("aria-expanded", "false");
    input.removeAttribute("aria-activedescendant");
    const prompt = !input.readOnly && current?.[0] === "";
    input.value = prompt ? "" : current?.[1] ?? "";
    input.placeholder = prompt ? current[1] : "";
    input.title = current?.[1] ?? "";
    input.lang = current?.[3] ?? lang;
    first = active = -1;
    matches = entries;
    list.replaceChildren();
  }

  function setValue(value, label) {
    if (String(current?.[0]) !== value) {
      current = entries.find(row => String(row[0]) === value);
      if (!current && label != null) current = [value, label];
    }
    if (!small || (current && !entries.includes(current))) {
      select.replaceChildren(...(current ? [option(current)] : []));
      hasAllOptions = false;
    } else if (!hasAllOptions) {
      select.replaceChildren(...entries.map(option));
      hasAllOptions = true;
    }
    select.value = value;
    close();
  }

  function choose(index) {
    const row = matches[index];
    if (!row || row[2]) return;
    const value = String(row[0]);
    const changed = value !== select.value;
    source?.remember?.(row);
    setValue(value, row[1]);
    if (changed) {
      select.dispatchEvent(new Event("input", {bubbles:true}));
      select.dispatchEvent(new Event("change", {bubbles:true}));
    }
  }

  function draw() {
    const offset = Math.floor(popup.scrollTop / (4 * rowHeight)) * 4;
    const start = Math.max(0, Math.min(matches.length - selectPageSize, offset - 4));
    if (start === first) return;
    first = start;
    const end = Math.min(matches.length, start + selectPageSize);
    const nodes = [];
    for (let index = start; index < end; index++) {
      const [value, label, disabled, language] = matches[index];
      const node = document.createElement("span");
      node.id = id(index);
      if (language) node.lang = language;
      node.className = "paged-select-option";
      node.textContent = node.title = label;
      node.setAttribute("role", "option");
      node.setAttribute("aria-posinset", String(index + 1));
      node.setAttribute("aria-setsize", more ? "-1" : String(matches.length));
      node.setAttribute("aria-selected", String(String(value) === select.value));
      if (disabled) node.setAttribute("aria-disabled", "true");
      if (index === active) node.setAttribute("data-active", "");
      node.onclick = event => { event.preventDefault(); choose(index); };
      nodes.push(node);
    }
    if (!nodes.length && !loading && !failed) {
      const empty = document.createElement("span");
      empty.className = "paged-select-option";
      empty.setAttribute("role", "status");
      empty.textContent = lang === "en" ? "No matches" : "Ничего не найдено";
      nodes.push(empty);
    }
    list.replaceChildren(...nodes);
    rowHeight = nodes[0]?.offsetHeight || rowHeight;
    list.style.paddingTop = start * rowHeight + "px";
    list.style.paddingBottom = (matches.length - end) * rowHeight + "px";
    if (active >= start && active < end) input.setAttribute("aria-activedescendant", id(active));
    else input.removeAttribute("aria-activedescendant");
  }

  function reveal(index) {
    active = index;
    if (index >= 0) {
      const top = index * rowHeight;
      if (top < popup.scrollTop) popup.scrollTop = top;
      else if (top + rowHeight > popup.scrollTop + popup.clientHeight) {
        popup.scrollTop = top + rowHeight - popup.clientHeight;
      }
    }
    first = -1;
    draw();
  }

  function showContinuation(noNewOptions = false) {
    // A provider can return a short page (e.g. after hiding models).
    // Keep the next page reachable even without a scrollbar.
    if (more && (noNewOptions || matches.length * rowHeight <= popup.clientHeight)) {
      status.textContent = lang === "en" ? "Show more" : "Показать ещё";
    }
  }

  async function loadMore() {
    if (!more || loading || popup.hidden) return;
    const request = revision;
    loading = true;
    failed = false;
    status.textContent = lang === "en" ? "Loading…" : "Загрузка…";
    try {
      if (before == null) {
        // A title search can scan many versions. Skip intermediate keystrokes.
        await new Promise(resolve => setTimeout(resolve, 120));
        if (request !== revision || select.isConnected === false) return;
      }
      const page = await source.load(query, before);
      if (request !== revision || select.isConnected === false) return;
      const initial = before == null;
      before = page.before;
      more = page.more;
      // A pinned selection can turn up again on a later page.
      const previousCount = matches.length;
      for (const row of page.entries) {
        if (query || !entries.some(entry => entry[0] === row[0]) && current?.[0] !== row[0]) matches.push(row);
      }
      loading = false;
      status.textContent = "";
      first = -1;
      if (initial) reveal(matches.findIndex(row => !row[2]));
      else draw();
      showContinuation(matches.length === previousCount);
    } catch {
      if (request !== revision) return;
      loading = false;
      failed = true;
      status.textContent = lang === "en" ? "Could not load options. Click here or press Enter to retry."
        : "Не удалось загрузить варианты. Нажмите здесь или Enter, чтобы повторить.";
    }
  }
  status.onclick = event => { event.preventDefault(); return loadMore(); };

  function open(text) {
    revision++;
    query = text.trim();
    const term = searchKey(query);
    loading = failed = false;
    status.textContent = "";
    more = Boolean(source);
    before = term ? null : source?.before;
    if (source) {
      matches = term ? [] : [...entries];
      if (!term && current && !entries.includes(current)) matches.splice(entries[0][0] === "" ? 1 : 0, 0, current);
    } else matches = term ? entries.filter(([, text]) => searchKey(text).includes(term)) : entries;
    if (popup.hidden) {
      popup.hidden = false;
      input.setAttribute("aria-expanded", "true");
      bounds = input.getBoundingClientRect();
      const above = window.innerHeight - bounds.bottom < 220 && bounds.top > window.innerHeight - bounds.bottom;
      root.classList.toggle("paged-select-above", above);
      // The top layer avoids clipping inside scrolling dialogs and tables.
      if (popup.showPopover) {
        popup.popover = "manual";
        const width = Math.min(window.innerWidth - 16, Math.max(bounds.width, 240));
        popup.style.width = width + "px";
        popup.style.left = Math.min(bounds.left, window.innerWidth - width - 8) + "px";
        popup.style.top = above ? "auto" : bounds.bottom + 4 + "px";
        popup.style.bottom = above ? window.innerHeight - bounds.top + 4 + "px" : "auto";
        popup.showPopover();
        window.addEventListener("scroll", closeOutside, true);
        window.addEventListener("resize", close);
      }
      const space = (above ? bounds.top : window.innerHeight - bounds.bottom) - 14;
      const visibleRows = Math.max(1, Math.min(7, Math.floor(space / rowHeight)));
      popup.style.maxHeight = (visibleRows * rowHeight + 2) + "px";
    }
    popup.scrollTop = 0;
    first = active = -1;
    if (source && term) {
      const pending = loadMore();
      draw();
      return pending;
    }
    draw();
    reveal(term ? matches.findIndex(row => !row[2]) : matches.indexOf(current));
    showContinuation();
  }

  popup.onmousedown = event => event.preventDefault();
  popup.onscroll = () => {
    if (popup.hidden) return;
    const top = active * rowHeight;
    if (active >= 0 && (top + rowHeight <= popup.scrollTop || top >= popup.scrollTop + popup.clientHeight)) {
      active = first = -1;
    }
    draw();
    if (more && !failed && popup.scrollHeight - popup.scrollTop - popup.clientHeight < rowHeight * 5) return loadMore();
  };
  input.onfocus = () => { if (!input.readOnly) input.select(); };
  input.onclick = () => {
    if (popup.hidden) {
      open("");
      if (!input.readOnly) input.select();
    } else if (input.readOnly) close();
  };
  // Filtering is only a draft. Parent forms must react to the committed
  // select events, never discard a preview while someone searches.
  input.oninput = event => {
    event?.stopPropagation();
    return open(input.value);
  };
  input.onchange = event => event.stopPropagation();
  input.onblur = close;
  input.onkeydown = event => {
    if (event.isComposing) return;
    const key = input.readOnly && event.key === " " ? "Enter" : event.key;
    if (popup.hidden) {
      if (!["ArrowDown", "ArrowUp", "Enter"].includes(key)) return;
      event.preventDefault();
      open("");
      if (!input.readOnly) input.select();
      return;
    }
    if (key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (key === "Enter") {
      event.preventDefault();
      if (failed) return loadMore();
      choose(active);
    } else if (["ArrowDown", "ArrowUp", "Home", "End", "PageDown", "PageUp"].includes(key)) {
      event.preventDefault();
      const step = ["ArrowDown", "Home", "PageDown"].includes(key) ? 1 : -1;
      const count = key.startsWith("Page") ? Math.max(1, Math.floor(popup.clientHeight / rowHeight)) : 1;
      const edge = step > 0 ? Math.ceil(popup.scrollTop / rowHeight)
        : Math.floor((popup.scrollTop + popup.clientHeight) / rowHeight) - 1;
      const target = active < 0 ? edge : active + step * count;
      let index = key === "Home" ? 0 : key === "End" ? matches.length - 1
        : Math.max(0, Math.min(matches.length - 1, target));
      while (matches[index]?.[2]) index += step;
      if (matches[index]) reveal(index);
      if (more && !failed && index >= matches.length - 5) return loadMore();
    }
  };
  controls.set(select, {root, input, close, setValue});
  setValue(String(chosen[0]));
  if (focused) input.focus();
  return input;
}

// Ask for the saved selection together with the first page, never the entire catalog.
export async function dropdownOptions(invoke, kind, lang, selected = null) {
  const read = (query, before, selected = null) => invoke("dropdown_options", {kind, lang, query, before, selected});
  const projects = new Map();
  const entry = item => {
    if (kind === "project") projects.set(item.value, item);
    return [item.value, item.label];
  };
  const first = await read("", null, selected || null);
  const entries = first.items.map(entry);
  if (first.selected) entries.unshift(entry(first.selected));
  const source = first.more ? {
    before: first.before,
    async load(query, before) {
      const page = await read(query, before);
      return {entries:page.items.map(entry), before:page.before, more:page.more};
    },
  } : undefined;
  return {entries, source, lookup: value => projects.get(String(value))};
}
