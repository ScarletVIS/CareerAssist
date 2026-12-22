import {readingSections} from "./reading-sections.mjs";

const sizeKey = "careerassist.readingSize";
let tipId = 0;

// Hovering a mark leaves keyboard focus on the previous control, often outside the reader.
if (typeof document !== "undefined") document.addEventListener("keydown", event => {
  if (event.key !== "Escape") return;
  const visible = document.querySelector(".reading-tip:not([hidden])");
  if (visible) {
    event.preventDefault();
    visible.dispatchEvent(new Event("dismiss"));
  }
});

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text != null) node.textContent = text;
  return node;
}

function control(text, label, action) {
  const button = element("button", "", text);
  button.type = "button";
  button.setAttribute("aria-label", label);
  button.onclick = action;
  return button;
}

export function readingButton(getText, options) {
  const {lang, title} = options;
  const label = lang === "en" ? "Read" : "Читать";
  const trigger = control(label, `${label} · ${title}`, () => {
    const dialog = element("dialog", "reading-dialog");
    dialog.setAttribute("aria-label", title);
    const close = lang === "en" ? "Close" : "Закрыть";
    const exit = control(close, close, () => dialog.close());
    exit.autofocus = true;
    dialog.append(readingView(getText(), options, [exit]));
    dialog.onclose = () => dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
  });
  trigger.setAttribute("aria-haspopup", "dialog");
  return trigger;
}

function sizeControls(root, en) {
  const group = element("div", "reading-size");
  const value = element("output");
  let size = 18;
  try {
    const stored = Number(localStorage.getItem(sizeKey));
    if (Number.isInteger(stored) && stored >= 15 && stored <= 24) size = stored;
  } catch { /* Reading also works without persistent preferences. */ }
  function resize(delta) {
    size += delta;
    root.style.setProperty("--reading-size", size + "px");
    value.textContent = size + " px";
    less.disabled = size <= 15;
    more.disabled = size >= 24;
    if (delta) {
      try { localStorage.setItem(sizeKey, String(size)); } catch { /* Session only. */ }
    }
  }
  const less = control("A−", en ? "Decrease font size" : "Уменьшить шрифт", () => resize(-1));
  const more = control("A+", en ? "Increase font size" : "Увеличить шрифт", () => resize(1));
  group.append(less, value, more);
  resize(0);
  return group;
}

function renderPart(part, first, {kind, renderText = (tag, text) => element(tag, "", text)}) {
  const block = element("section", "reading-part");
  block.tabIndex = -1;
  if (part.heading) {
    block.append(renderText(part.level === 2 ? "h4" : "h3", part.title));
  }
  if (first && kind === "resume" && !part.heading) {
    const [name, ...rest] = part.body.split("\n");
    if (name.length <= 80) {
      block.classList.add("reading-profile");
      block.append(element("h3", "", name));
      if (rest.length) block.append(element("p", "", rest.join("\n")));
      return block;
    }
  }
  if (!part.body) return block;
  const paragraph = renderText("p", part.body);
  // A comma can be part of a vacancy URL. Keep such paragraphs intact.
  if (part.heading && /^(навыки|skills|стек|stack):?$/iu.test(part.title) && !paragraph.querySelector("a")) {
    const skills = element("div", "reading-skills");
    for (const skill of part.body.split(/,\s*/u)) skills.append(element("span", "", skill));
    block.append(skills);
  } else block.append(paragraph);
  return block;
}

// The reader owns only its DOM. The editor and the stored document keep the original string.
export function readingView(text, options, actions = []) {
  const {lang, title} = options;
  const en = lang === "en";
  const parts = readingSections(text, options);
  const root = element("div", "reading-view");
  const header = element("div", "reading-bar");
  header.append(element("h2", "", title), sizeControls(root, en), ...actions);
  const stage = element("div", "reading-stage");
  const page = element("div", "reading-page");
  page.setAttribute("role", "region");
  page.setAttribute("aria-label", title);
  page.tabIndex = 0;
  const prose = element("div", "reading-prose");
  const blocks = parts.map((part, i) => renderPart(part, i === 0, options));
  prose.append(...blocks);
  if (options.footer) prose.append(options.footer());
  if (!parts.length) prose.append(element("p", "", en ? "No text yet." : "Текста пока нет."));
  page.append(prose);
  stage.append(page);
  root.append(header, stage);
  if (parts.length > 1) navigation(stage, page, blocks, parts, en);
  return root;
}

function navigation(stage, page, blocks, parts, en) {
  const rail = element("nav", "reading-rail");
  rail.setAttribute("aria-label", en ? "Contents" : "Содержание");
  const tip = element("div", "reading-tip");
  tip.id = "reading-tip-" + ++tipId;
  tip.setAttribute("role", "tooltip");
  tip.hidden = true;
  let current = 0;
  let selectedTop;
  let anchor;
  let timer;
  function hide() {
    clearTimeout(timer);
    tip.hidden = true;
    anchor?.removeAttribute("aria-describedby");
    anchor = null;
  }
  function delayHide() { clearTimeout(timer); timer = setTimeout(hide, 140); }
  function show(button, part) {
    hide();
    anchor = button;
    button.setAttribute("aria-describedby", tip.id);
    tip.replaceChildren(element("b", "", part.title));
    if (part.body && part.title !== part.body) tip.append(element("p", "", part.body.slice(0, 250)));
    tip.hidden = false;
    const box = button.getBoundingClientRect();
    const center = box.top - stage.getBoundingClientRect().top + box.height / 2;
    tip.style.top = Math.max(0, Math.min(center - tip.offsetHeight / 2, stage.clientHeight - tip.offsetHeight)) + "px";
  }
  tip.onpointerenter = () => clearTimeout(timer);
  tip.onpointerleave = delayHide;
  tip.addEventListener("dismiss", hide);
  function activate(i) {
    marks[current].removeAttribute("aria-current");
    current = i;
    const mark = marks[i];
    mark.setAttribute("aria-current", "location");
    if (mark.offsetTop < rail.scrollTop) rail.scrollTop = mark.offsetTop;
    else if (mark.offsetTop + mark.offsetHeight > rail.scrollTop + rail.clientHeight) {
      rail.scrollTop = mark.offsetTop + mark.offsetHeight - rail.clientHeight;
    }
  }
  const marks = parts.map((part, i) => {
    const button = control("", part.title, () => {
      hide();
      const target = blocks[i];
      page.scrollTop += target.getBoundingClientRect().top - page.getBoundingClientRect().top - 16;
      selectedTop = page.scrollTop;
      target.focus({preventScroll: true});
      activate(i);
    });
    if (part.level === 2) button.className = "reading-submark";
    button.onpointerenter = event => { if (event.pointerType !== "touch") show(button, part); };
    button.onpointerleave = delayHide;
    button.onfocus = () => show(button, part);
    button.onblur = hide;
    rail.append(button);
    return button;
  });
  stage.prepend(rail, tip);
  activate(0);
  rail.onscroll = hide;
  page.onscroll = () => {
    if (page.scrollTop === selectedTop) return;
    selectedTop = undefined;
    const limit = page.getBoundingClientRect().top + Math.min(96, page.clientHeight / 4);
    let i = current;
    if (page.scrollTop <= 1) i = 0;
    else if (page.scrollTop + page.clientHeight >= page.scrollHeight - 1) i = blocks.length - 1;
    else {
      while (i > 0 && blocks[i].getBoundingClientRect().top > limit) i--;
      while (i + 1 < blocks.length && blocks[i + 1].getBoundingClientRect().top <= limit) i++;
    }
    if (i !== current) activate(i);
  };
}
