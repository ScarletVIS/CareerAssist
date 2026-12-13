const maxVacancies = 100;
const maxBytes = 1024 * 1024;
const csvFields = new Set(["title", "company", "description", "skills", "job_url", "job_url_direct", "site", "id"]);

function fail(ru, en) {
  throw new Error(`${ru} / ${en}`);
}

function checkCount(count) {
  if (count > maxVacancies) fail("Разделите ввод на группы по 100 вакансий.", "Use batches of up to 100 vacancies.");
}

function sourceUrl(value, number) {
  const text = value.trim();
  if (!text) return "";
  let url;
  try {
    url = new URL(text);
  } catch { /* Report the affected vacancy below. */ }
  if (!url || !/^https?:\/\//i.test(text) || /[\s\\\x00-\x1f\x7f]/u.test(text) || url.username || url.password) {
    fail(`Вакансия ${number}: укажите ссылку HTTP(S) без учётных данных.`,
      `Vacancy ${number}: enter an HTTP(S) URL without credentials.`);
  }
  return text;
}

function skills(value) {
  const names = new Map();
  for (const part of value.split(/[,;\r\n]/u)) {
    const name = part.trim().replace(/\s+/gu, " ");
    if (name && !names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
  }
  return [...names.values()];
}

function readCsv(text) {
  const rows = [];
  let pos = 0;
  while (pos < text.length) {
    const number = rows.length + 1;
    const row = [];
    const invalid = () => fail(`Проверьте кавычки в записи CSV №${number}.`, `Check quoting in CSV record ${number}.`);
    while (true) {
      if (row.length >= 128) fail("В CSV больше 128 столбцов.", "The CSV has more than 128 columns.");
      const quoted = text[pos] === '"';
      const start = quoted ? ++pos : pos;
      if (quoted) {
        while (true) {
          pos = text.indexOf('"', pos);
          if (pos < 0) invalid();
          if (text[pos + 1] !== '"') break;
          pos += 2;
        }
        row.push(text.slice(start, pos).replaceAll('""', '"'));
        pos++;
      } else {
        while (pos < text.length && !',\r\n'.includes(text[pos])) {
          if (text[pos] === '"') invalid();
          pos++;
        }
        row.push(text.slice(start, pos));
      }
      if (text[pos] !== ',') break;
      pos++;
    }
    if (pos < text.length && text[pos] !== '\n' && text[pos] !== '\r') invalid();
    if (text[pos] === '\r') pos++;
    if (text[pos] === '\n') pos++;
    if (row.length > 1 || row[0].trim()) rows.push(row);
    checkCount(rows.length - 1);
  }
  return rows;
}

function csvVacancies(text) {
  const [header, ...records] = readCsv(text);
  const keys = header.map(key => key.trim().toLowerCase());
  if (!keys.includes("title")) fail("Добавьте столбец title в CSV.", "Include the title column in the CSV.");
  if (new Set(keys).size !== keys.length) fail("Названия столбцов в CSV повторяются.", "CSV column names must be unique.");
  if (!records.length) fail("После заголовка CSV нет вакансий.", "The CSV has a header but no vacancies.");
  return records.map((row, i) => {
    if (row.length !== keys.length) {
      fail(`В записи CSV №${i + 2} неверное число столбцов.`, `Incorrect column count in CSV record ${i + 2}.`);
    }
    const field = key => row[keys.indexOf(key)] ?? "";
    const title = field("title").trim();
    if (!title) fail(`В записи CSV №${i + 2} нет названия.`, `Missing title in CSV record ${i + 2}.`);
    return {title, company: field("company").trim(), skills: skills(field("skills")),
      description: field("description"), url: sourceUrl(field("job_url").trim() || field("job_url_direct"), i + 1)};
  });
}

function textVacancy(block, index, source) {
  const lines = block.split(/\r\n|[\r\n]/u).map(line => line.trim());
  const titleLine = lines.find(line => /^(?:title|должность|вакансия|название)\s*:/iu.test(line)) ?? lines[0];
  const title = titleLine.replace(/^(?:title|должность|вакансия|название)\s*:\s*/iu, "").replace(/^#{1,6}\s+/u, "");
  const company = lines.find(line => /^(?:company|компания|работодатель)\s*:/iu.test(line));
  const skillLines = lines.filter(line => /^(?:required skills|skills|обязательные навыки|ключевые навыки|навыки)\s*:/iu.test(line));
  const urlLine = lines.find(line => /^(?:url|ссылка)\s*:/iu.test(line));
  const url = urlLine ? urlLine.slice(urlLine.indexOf(":") + 1) : lines.find(line => /^https?:\/\/\S+$/iu.test(line));
  return {title, company: company ? company.slice(company.indexOf(":") + 1).trim() : "",
    skills: skills(skillLines.map(line => line.slice(line.indexOf(":") + 1)).join("\n")),
    description: block, url: source ?? sourceUrl(url ?? "", index + 1)};
}

export function parseVacancies(text, {source} = {}) {
  if (typeof text !== "string") fail("Вставьте текст вакансии.", "Paste vacancy text.");
  if (text.length > maxBytes || new TextEncoder().encode(text).length > maxBytes) {
    fail("Размер вставки превышает 1 МиБ.", "The pasted text exceeds 1 MiB.");
  }
  // Trim around records only after parsing CSV to retain the original description.
  const input = text.trimStart();
  if (!input) fail("Вставьте текст вакансии.", "Paste vacancy text.");
  if (source) return [textVacancy(input.trimEnd(), 0, sourceUrl(source, 1))];
  const firstLine = input.split(/[\r\n]/u, 1)[0];
  const keys = firstLine.split(",").map(key => key.trim().replace(/^"(.*)"$/u, "$1").toLowerCase());
  if (keys.length > 1 && (keys.includes("title") || keys.filter(key => csvFields.has(key)).length >= 2)) {
    return csvVacancies(input);
  }
  if (/^- \[ \]\s+/u.test(input)) {
    const lines = input.trimEnd().split(/\r\n|[\r\n]/u).filter(line => line.trim());
    checkCount(lines.length);
    return lines.map((line, index) => {
      const match = /^- \[ \]\s+(\S+)\s*\|\s*([^|]*)\|\s*(.+)$/u.exec(line.trim());
      if (!match) fail(`Строка ${index + 1}: ожидается «- [ ] URL | Компания | Должность».`,
        `Line ${index + 1}: expected "- [ ] URL | Company | Role".`);
      return {title: match[3].trim(), company: match[2].trim(), skills: [], description: "", url: sourceUrl(match[1], index + 1)};
    });
  }
  const blocks = input.split(/^[\t ]*---[\t ]*$/mu).map(block => block.trim()).filter(Boolean);
  if (!blocks.length) fail("Вставьте текст вакансии.", "Paste vacancy text.");
  checkCount(blocks.length);
  return blocks.map((block, index) => textVacancy(block, index));
}
