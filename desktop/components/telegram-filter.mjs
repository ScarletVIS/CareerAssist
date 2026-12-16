// U+001F was forbidden in legacy filters. A literal " | " in an old
// schedule must not broaden the search or change automatic applications.
const separator = "\u001f";

export function displayTelegramFilter(value = "") {
  return value.replaceAll(separator, " | ");
}

export function saveTelegramFilter(value, previous = "") {
  const text = value.trim();
  return text === displayTelegramFilter(previous) ? previous
    : text.split(" | ").map(term => term.trim()).join(separator);
}
