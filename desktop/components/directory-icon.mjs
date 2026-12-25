const paths = {
  mail: "M3 5h18v14H3ZM3 6l9 7 9-7",
  search: "M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM16 16l5 5",
  right: "m9 6 6 6-6 6",
  clock: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 7v5l3 2",
  info: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 11v5m0-9v.5",
  link: "m9 15 6-6M8 10 5 13a4.2 4.2 0 0 0 6 6l3-3m2-2 3-3a4.2 4.2 0 0 0-6-6l-3 3",
  spark: "M10 3c1 7 2 8 9 9-7 1-8 2-9 9-1-7-2-8-9-9 7-1 8-2 9-9ZM19 2v6m-3-3h6",
  himalayas: "m2 19 7-13 4 7 3-5 6 11H2Z",
  box: "M3 12h5l2 3h4l2-3h5M3 12l3-8h12l3 8v7H3Z",
};

export function directoryIcon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const icon = document.createElementNS(ns, "svg");
  icon.setAttribute("viewBox", "0 0 24 24");
  icon.setAttribute("class", "directory-icon");
  icon.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", paths[name]);
  icon.append(path);
  return icon;
}
