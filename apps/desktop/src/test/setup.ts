// jsdom implements no layout, so it lacks the scrolling APIs the result list calls.
// Stub them as no-ops; layout itself is covered by the screenshot checks.
if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}
