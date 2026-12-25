import { useSyncExternalStore } from "react";

export class Store<T extends object> {
  private watchers = new Set<() => void>();
  constructor(public value: T) {}
  set(change: Partial<T> | ((v: T) => Partial<T>)) {
    this.value = { ...this.value, ...(typeof change === "function" ? change(this.value) : change) };
    this.watchers.forEach((f) => f());
  }
  subscribe = (f: () => void) => {
    this.watchers.add(f);
    return () => void this.watchers.delete(f);
  };
}
/** `pick` must return something that stays the same while nothing changed: a field, not a new object. */
export function useStore<T extends object, R>(s: Store<T>, pick: (v: T) => R): R {
  return useSyncExternalStore(s.subscribe, () => pick(s.value));
}
