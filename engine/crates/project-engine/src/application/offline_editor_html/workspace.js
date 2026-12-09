"use strict";

const chapterList = document.getElementById("workspace-chapters-list");
const chapterSearch = document.getElementById("workspace-search");
const clearSearch = document.getElementById("workspace-clear-search");
const chapterFilter = document.getElementById("workspace-filter");
const chapterResult = document.getElementById("workspace-search-result");
// Comparison only; never change the displayed title, selected chapter, or saved text.
const normalizeChapterQuery = (text) => text.trim().normalize("NFC").toLowerCase()
  .replace(/[يى]/g, "ی").replace(/ك/g, "ک")
  .replace(/[\u0660-\u0669\u06F0-\u06F9]/g, (digit) => String(digit.charCodeAt(0) % 16))
  .replace(/\s+/gu, " ");
const compactPersian = (text) => text.replace(
  /([\u0621-\u063A\u0641-\u064A\u0671-\u06D3])[ \u200C]+(?=[\u0621-\u063A\u0641-\u064A\u0671-\u06D3])/gu, "$1",
);
const indexedChapters = Array.from(chapterList.children, (row, index) => {
  const label = normalizeChapterQuery(
    [row.querySelector("span")?.textContent, row.querySelector("bdi")?.textContent].filter(Boolean).join(" "),
  );
  return {row, number: index + 1, label, compactLabel: compactPersian(label)};
});

let singleMatch = null;

function filterWorkspaceChapters() {
  clearSearch.hidden = !chapterSearch.value;
  const query = normalizeChapterQuery(chapterSearch.value);
  const compact = compactPersian(query);
  const explicitNumber = /^(?:chapter|فصل)\s+(\d{1,3})$/u.exec(query)?.[1];
  const bareNumber = /^\d{1,3}$/u.test(query) && Number(query) >= 1 && Number(query) <= indexedChapters.length;
  const numberQuery = explicitNumber !== undefined ? Number(explicitNumber) : bareNumber ? Number(query) : null;
  let count = 0;
  let first = null;
  for (const {row, number, label, compactLabel} of indexedChapters) {
    row.hidden = numberQuery === null
      ? !label.includes(query) && !compactLabel.includes(compact)
      : number !== numberQuery;
    if (!row.hidden) {
      count++;
      if (count === 1) first = row;
    }
  }
  singleMatch = query && count === 1 ? first.querySelector("a") : null;
  let message = query ? (count ? count + " of " + indexedChapters.length + " chapters" : "No matching chapters.") : "";
  if (singleMatch) message += ". Press Enter to open.";
  if (chapterResult.textContent !== message) chapterResult.textContent = message;
}

function clearWorkspaceSearch() {
  chapterSearch.value = "";
  // Move focus before hiding a focused Clear search button.
  chapterSearch.focus();
  filterWorkspaceChapters();
}

if (indexedChapters.length >= 8) {
  clearSearch.addEventListener("click", clearWorkspaceSearch);
  chapterSearch.addEventListener("input", filterWorkspaceChapters);
  chapterSearch.addEventListener("keydown", (event) => {
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter" && singleMatch && !event.repeat &&
        !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey) {
      event.preventDefault();
      singleMatch.click();
      return;
    }
    if (event.key !== "Escape" || !chapterSearch.value) return;
    event.preventDefault();
    clearWorkspaceSearch();
  });
  chapterFilter.hidden = false;
  filterWorkspaceChapters();
}
