// Picks the variant from the URL hash: "#light", "#dark", "#<key>-light" or "#<key>-dark".
// Sets data-theme on <html> (readme.css switches the colours with it), points every
// <img data-shot="name"> at docs/images/screenshots/name-<theme>.png and, when the page defines
// window.render(key), lets it fill in the content for that key.
const [key, theme] = (() => {
  const hash = location.hash.slice(1) || "dark";
  const cut = hash.lastIndexOf("-");
  return cut < 0 ? ["", hash] : [hash.slice(0, cut), hash.slice(cut + 1)];
})();
document.documentElement.dataset.theme = theme;
if (typeof window.render === "function") window.render(key, theme);
for (const img of document.querySelectorAll("img[data-shot]")) {
  img.src = `../../../docs/images/screenshots/${img.dataset.shot}-${theme}.png`;
}
