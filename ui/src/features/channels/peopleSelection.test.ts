import { afterEach, describe, expect, it, vi } from "vitest";
import {
  clearPeopleSelection,
  getPeopleSelection,
  isPersonSelected,
  peopleToMove,
  prunePeopleSelection,
  selectPeopleRange,
  sharedChannelOf,
  subscribePeopleSelection,
  togglePerson,
} from "./peopleSelection";

const ORDER = [10, 11, 12, 13, 14];

afterEach(clearPeopleSelection);

describe("picking people in the tree", () => {
  it("toggles single people and tells subscribers", () => {
    const changed = vi.fn();
    const unsubscribe = subscribePeopleSelection(changed);
    togglePerson(11);
    togglePerson(13);
    expect([...getPeopleSelection()]).toEqual([11, 13]);
    togglePerson(11);
    expect(isPersonSelected(11)).toBe(false);
    expect(isPersonSelected(13)).toBe(true);
    expect(changed).toHaveBeenCalledTimes(3);
    unsubscribe();
    togglePerson(12);
    expect(changed).toHaveBeenCalledTimes(3);
  });

  it("picks the range from the last picked person in either direction", () => {
    togglePerson(11);
    selectPeopleRange(ORDER, 13);
    expect([...getPeopleSelection()]).toEqual([11, 12, 13]);
    selectPeopleRange(ORDER, 10);
    expect([...getPeopleSelection()]).toEqual([10, 11]);
  });

  it("picks just the person for a range without a starting point and ignores unknown people", () => {
    selectPeopleRange(ORDER, 12);
    expect([...getPeopleSelection()]).toEqual([12]);
    selectPeopleRange(ORDER, 99);
    expect([...getPeopleSelection()]).toEqual([12]);
  });

  it("forgets the starting point of a range when cleared", () => {
    togglePerson(10);
    clearPeopleSelection();
    expect(getPeopleSelection().size).toBe(0);
    selectPeopleRange(ORDER, 13);
    expect([...getPeopleSelection()]).toEqual([13]);
  });

  it("drops people who left and keeps the selection object when nobody did", () => {
    togglePerson(10);
    togglePerson(11);
    const before = getPeopleSelection();
    prunePeopleSelection(new Set([10, 11, 12]));
    expect(getPeopleSelection()).toBe(before);
    prunePeopleSelection(new Set([11]));
    expect([...getPeopleSelection()]).toEqual([11]);
  });

  it("moves the whole selection only when the person is part of it", () => {
    togglePerson(10);
    togglePerson(11);
    expect(peopleToMove(11).sort()).toEqual([10, 11]);
    expect(peopleToMove(12)).toEqual([12]);
  });
});

describe("sharedChannelOf", () => {
  const users = new Map([
    [1, { channelId: 5 }],
    [2, { channelId: 5 }],
    [3, { channelId: 6 }],
  ]);

  it("returns the channel all of them sit in", () => {
    expect(sharedChannelOf(users, [1, 2])).toBe(5);
  });

  it("returns null for different channels, unknown people or nobody", () => {
    expect(sharedChannelOf(users, [1, 3])).toBeNull();
    expect(sharedChannelOf(users, [1, 99])).toBeNull();
    expect(sharedChannelOf(users, [])).toBeNull();
  });
});
