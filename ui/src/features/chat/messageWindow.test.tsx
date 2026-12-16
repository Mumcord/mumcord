import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../../api";
import { useMessageWindow } from "./messageWindow";

function messages(count: number): ChatMessage[] {
  return Array.from({ length: count }, (_, i) => ({ id: String(i) }) as ChatMessage);
}

describe("useMessageWindow", () => {
  it("draws everything while the conversation is short", () => {
    const list = messages(3);
    const { result } = renderHook(() => useMessageWindow(list, "a", 5));
    expect(result.current.shown).toBe(list);
    expect(result.current.hidden).toBe(0);
  });

  it("draws only the newest messages and reveals older ones step by step", () => {
    const list = messages(12);
    const { result } = renderHook(() => useMessageWindow(list, "a", 5));
    expect(result.current.shown.map((m) => m.id)).toEqual(["7", "8", "9", "10", "11"]);
    expect(result.current.hidden).toBe(7);
    act(() => {
      result.current.showOlder();
    });
    expect(result.current.hidden).toBe(2);
    act(() => {
      result.current.showOlder();
    });
    expect(result.current.hidden).toBe(0);
    expect(result.current.shown).toHaveLength(12);
  });

  it("always draws messages that arrive later", () => {
    const { result, rerender } = renderHook(({ list }) => useMessageWindow(list, "a", 5), {
      initialProps: { list: messages(12) },
    });
    rerender({ list: messages(14) });
    expect(result.current.shown.at(-1)?.id).toBe("13");
    expect(result.current.shown[0]?.id).toBe("7");
  });

  it("starts again at the newest messages when another conversation is shown", () => {
    const { result, rerender } = renderHook(({ list, key }) => useMessageWindow(list, key, 5), {
      initialProps: { list: messages(12), key: "a" },
    });
    act(() => {
      result.current.showOlder();
    });
    rerender({ list: messages(20), key: "b" });
    expect(result.current.hidden).toBe(15);
  });
});
