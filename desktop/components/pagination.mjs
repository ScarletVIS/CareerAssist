import {selectPageSize, setSelectOptions, setSelectValue} from "./paged-select.mjs";

const pageSize = 20;

export function createPagination({lang, label, onPageChange}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const element = document.createElement("nav");
  element.className = "actions list-pagination";
  element.setAttribute("aria-label", label);
  element.hidden = true;

  let page = 1;
  let pageCount = 0;

  function pageOptions(query, before) {
    const entries = [];
    let number = before ?? 0;
    while (number < pageCount && entries.length < selectPageSize) {
      const label = String(++number);
      if (label.includes(query)) entries.push([label, label]);
    }
    return {entries, before:number, more:number < pageCount};
  }

  function changePage(nextPage) {
    if (!Number.isInteger(nextPage) || nextPage === page || nextPage < 1 || nextPage > pageCount) return;
    page = nextPage;
    return onPageChange((page - 1) * pageSize);
  }

  function pageButton(label, targetPage) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.onclick = () => changePage(targetPage());
    return button;
  }

  const first = pageButton(tr("Первая", "First"), () => 1);
  const previous = pageButton(tr("Назад", "Previous"), () => page - 1);
  const choice = document.createElement("label");
  choice.className = "list-pagination-control";
  const caption = document.createElement("span");
  caption.textContent = tr("Страница", "Page");
  const select = document.createElement("select");
  select.setAttribute("aria-label", tr("Перейти на страницу", "Go to page"));
  select.onchange = () => changePage(Number(select.value));
  const total = document.createElement("span");
  choice.append(caption, select, total);
  const next = pageButton(tr("Дальше", "Next"), () => page + 1);
  const last = pageButton(tr("Последняя", "Last"), () => pageCount);
  const status = document.createElement("span");
  status.className = "list-pagination-status";
  status.setAttribute("role", "status");
  element.append(first, previous, choice, next, last, status);

  return {
    element,
    update(totalItems, preferredIndex) {
      const count = Math.max(1, Math.ceil(totalItems / pageSize));
      if (pageCount !== count) {
        pageCount = count;
        const pages = pageOptions("", null);
        const source = pages.more ? {before:pages.before, load:pageOptions} : undefined;
        setSelectOptions(select, pages.entries, {lang, label:tr("Перейти на страницу", "Go to page"), value:page, source});
        total.textContent = tr(`из ${pageCount}`, `of ${pageCount}`);
      }
      if (preferredIndex >= 0) {
        page = Math.floor(preferredIndex / pageSize) + 1;
      }
      page = Math.min(page, pageCount);
      element.hidden = pageCount === 1;
      first.disabled = previous.disabled = page === 1;
      next.disabled = last.disabled = page === pageCount;
      setSelectValue(select, page, String(page));
      const pageStatus = tr(`Страница ${page} из ${pageCount}`, `Page ${page} of ${pageCount}`);
      if (status.textContent !== pageStatus) status.textContent = pageStatus;

      const start = (page - 1) * pageSize;
      return {start, end: Math.min(start + pageSize, totalItems)};
    },
    reset() {
      page = 1;
    },
  };
}
