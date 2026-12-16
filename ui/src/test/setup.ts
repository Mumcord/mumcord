import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { afterAll, afterEach } from "vitest";

afterEach(() => {
  cleanup();
});

// `findBy…` and `waitFor` wait for a condition and return as soon as it holds, so a longer limit
// costs a passing test nothing. Testing Library's default of 1 s is too short when the whole suite
// runs its files in parallel on a busy CI runner: a dialog that opens in a few milliseconds alone
// then sometimes takes longer than a second. 3 s stays below Vitest's 5 s test timeout, so a
// condition that never holds still fails with Testing Library's readable "Unable to find" message.
configure({ asyncUtilTimeout: 3000 });

// Since 31.2 jsdom has matchMedia and always reports a light system. Tests expect a system without a
// preference (Mumcord is then dark); a test that needs one stubs matchMedia itself.
if (typeof window !== "undefined") Reflect.deleteProperty(window, "matchMedia");

// jsdom has no layout, so it has no scrollIntoView either.
if (typeof Element !== "undefined") Element.prototype.scrollIntoView = () => undefined;

// jsdom drives requestAnimationFrame from one long-lived interval on the window. Vitest's fake
// timers take that interval over, and switching back to real timers does not give it back: jsdom
// still thinks a rendering update is scheduled, so every later frame is dropped and anything that
// batches per frame (avatars, drawn rows) never catches up. Run each frame from a fresh timer
// instead, so both timer implementations keep animating.
const frames = new Map<number, ReturnType<typeof setTimeout>>();
let lastFrame = 0;
globalThis.requestAnimationFrame = (callback: FrameRequestCallback): number => {
  const handle = ++lastFrame;
  frames.set(
    handle,
    setTimeout(() => {
      frames.delete(handle);
      callback(performance.now());
    }, 16),
  );
  return handle;
};
globalThis.cancelAnimationFrame = (handle: number): void => {
  const timer = frames.get(handle);
  if (timer !== undefined) clearTimeout(timer);
  frames.delete(handle);
};

// A frame still waiting when a test file ends would run after its jsdom is gone and fail the
// whole run with "document is not defined". A page drops its pending frames on unload too.
afterAll(() => {
  frames.forEach((timer) => {
    clearTimeout(timer);
  });
  frames.clear();
});
