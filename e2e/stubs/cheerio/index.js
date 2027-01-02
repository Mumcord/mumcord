// WebdriverIO loads cheerio for getHTML() only, which our tests do not call. The real package brings
// in domutils versions with open advisories (#1195), so this takes its place. WebdriverIO itself may
// call getHTML() to describe an element that did not become interactable, hence the hint.
export function load() {
  throw new Error(
    "getHTML() is not available, cheerio is replaced by e2e/stubs/cheerio (#1195). " +
      "If the test did not call it, an element did not become interactable.",
  );
}
