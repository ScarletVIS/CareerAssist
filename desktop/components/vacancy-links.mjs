import {providerError} from "./ai-draft.mjs";
import {element} from "./application-fields.mjs";

// Limit scheme-less links to familiar forms. "Node.js/Express" is a skill, not a URL.
const start = String.raw`(?:https?://|www\.(?=[\p{L}\d-]+\.[\p{L}\d])|(?:t\.me|hh\.ru|linkedin\.com)/)`;
const startsWithAddress = new RegExp("^" + start, "iu");
const addresses = new RegExp(String.raw`(?:^|[\s([{"'«“„<:•—–,;])(${start}(?:(?![,;]${start})[^\s<>"«»“”„])+)`, "giu");

function webUrl(address) {
  const url = /^https?:\/\//i.test(address) ? address : "https://" + address;
  if (/[\s\\\p{Cc}]/u.test(url) || !/^https?:\/\/[^/?#@]+(?:[/?#]|$)/i.test(url)) return;
  try {
    return new URL(url).href;
  } catch { /* Leave malformed links visible as plain text. */ }
}

export function externalLink(label, url, {invoke, lang}) {
  const anchor = element("a", label, "vacancy-link");
  anchor.href = url;
  anchor.title = url;
  anchor.target = "_blank";
  anchor.rel = "noopener noreferrer";
  let error;
  anchor.onclick = async event => {
    event.preventDefault();
    if (anchor.hasAttribute("aria-busy")) return;
    anchor.setAttribute("aria-busy", "true");
    error?.remove();
    try {
      await invoke("open_vacancy_link", {url});
    } catch (cause) {
      error = element("span", providerError(cause, lang), "workspace-error");
      error.setAttribute("role", "alert");
      anchor.after(error);
    } finally {
      anchor.removeAttribute("aria-busy");
    }
  };
  return anchor;
}

// Strip sentence punctuation and enclosing brackets, keeping balanced URL paths.
function addressInProse(value) {
  const balance = {")": 0, "]": 0, "}": 0};
  const pairs = {"(": ")", "[": "]", "{": "}"};
  for (const ch of value) {
    if (pairs[ch]) balance[pairs[ch]]++;
    if (ch in balance) balance[ch]--;
  }
  let end = value.length;
  while (end) {
    const last = value[end - 1];
    if (balance[last] < 0) balance[last]++;
    else if (!/[.,;:!?…'’]/u.test(last)) break;
    end--;
  }
  return value.slice(0, end);
}

export function vacancyText(tag, text, options) {
  const block = element(tag);
  let offset = 0;
  if (options.invoke && text) {
    for (const match of text.matchAll(addresses)) {
      const address = addressInProse(match[1]);
      const url = webUrl(address);
      if (!url) continue;
      const start = match.index + match[0].length - match[1].length;
      if (start > offset) block.append(text.slice(offset, start));
      block.append(externalLink(address, url, options));
      offset = start + address.length;
    }
  }
  if (!offset) block.textContent = text ?? "";
  else if (offset < text.length) block.append(text.slice(offset));
  return block;
}

export function vacancySourceLine(source, options) {
  const line = element("small");
  // The saved URL is a separate field. Its final punctuation can be significant.
  const address = source.url || source.site;
  const url = options.invoke && source.url && startsWithAddress.test(address) && webUrl(address);
  if (url) line.append(externalLink(address, url, options));
  else line.textContent = address ?? "";
  return line;
}
