/**
 * Hooks for the work plugins do most: loading data, fetching, storage and preferences.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Cache, getPreferenceValues, LocalStorage, type StorageValue } from "./api";
import { fetch, Headers, type RequestInit, type Response } from "./fetch";

/** The state of an asynchronous load. */
export interface AsyncState<T> {
  /** The latest result; `initialData` until the first load finishes. */
  data: T | undefined;
  /** Why the latest load failed. */
  error: Error | undefined;
  /** Whether a load is running. */
  isLoading: boolean;
  /** Loads again. */
  revalidate(): void;
  /** Replaces the data without loading, for optimistic updates. */
  mutate(data: T | undefined): void;
}

export interface PromiseOptions<T> {
  /** `false` waits; for loads that need input first. */
  execute?: boolean;
  initialData?: T;
  onData?(data: T): void;
  onError?(error: Error): void;
}

const asError = (error: unknown): Error =>
  error instanceof Error ? error : new Error(String(error));

/**
 * Runs `fn(...args)` when the component mounts and whenever `args` change, and keeps its
 * result. Results of loads that were overtaken by newer ones are dropped.
 */
export function usePromise<T, A extends unknown[]>(
  fn: (...args: A) => Promise<T>,
  args: A = [] as unknown as A,
  options: PromiseOptions<T> = {},
): AsyncState<T> {
  const execute = options.execute ?? true;
  const [state, setState] = useState<{
    data: T | undefined;
    error: Error | undefined;
    isLoading: boolean;
  }>({ data: options.initialData, error: undefined, isLoading: execute });
  const latest = useRef({ fn, options });
  latest.current = { fn, options };
  const generation = useRef(0);
  const [revision, setRevision] = useState(0);
  const key = JSON.stringify(args);

  useEffect(() => {
    if (!execute) {
      setState((current) => ({ ...current, isLoading: false }));
      return;
    }
    const run = ++generation.current;
    setState((current) => ({ ...current, isLoading: true }));
    const parsed = JSON.parse(key) as A;
    latest.current
      .fn(...parsed)
      .then((data) => {
        if (run !== generation.current) return;
        setState({ data, error: undefined, isLoading: false });
        latest.current.options.onData?.(data);
      })
      .catch((error: unknown) => {
        if (run !== generation.current) return;
        const failure = asError(error);
        setState((current) => ({ ...current, error: failure, isLoading: false }));
        if (latest.current.options.onError) latest.current.options.onError(failure);
        else console.error(failure.message);
      });
    // `revision` forces a reload.
    void revision;
  }, [key, execute, revision]);

  const revalidate = useCallback(() => setRevision((value) => value + 1), []);
  const mutate = useCallback(
    (data: T | undefined) => setState((current) => ({ ...current, data })),
    [],
  );
  return { ...state, revalidate, mutate };
}

export interface FetchOptions<T, R = unknown> extends RequestInit, PromiseOptions<T> {
  /** Turns the response into data; JSON by default, text for non-JSON responses. */
  parseResponse?(response: Response): Promise<R>;
  /** Maps the parsed response to the data kept. */
  mapResult?(result: R): T;
}

async function parseDefault(response: Response): Promise<unknown> {
  if (!response.ok) {
    throw new Error(`${response.status} ${response.statusText}`.trim());
  }
  const type = response.headers.get("content-type") ?? "";
  return type.includes("json") ? response.json() : response.text();
}

/** Fetches a URL (needs the `network` capability for its host) and keeps the result. */
export function useFetch<T = unknown, R = unknown>(
  url: string,
  options: FetchOptions<T, R> = {},
): AsyncState<T> {
  const { parseResponse, mapResult, execute, initialData, onData, onError, ...init } = options;
  const latest = useRef({ parseResponse, mapResult });
  latest.current = { parseResponse, mapResult };
  const request = JSON.stringify({
    url,
    method: init.method ?? "GET",
    headers: [...new Headers(init.headers)],
    body: typeof init.body === "string" ? init.body : (init.body?.toString() ?? null),
  });
  const load = useCallback(async (key: string) => {
    const {
      url: target,
      method,
      headers,
      body,
    } = JSON.parse(key) as {
      url: string;
      method: string;
      headers: [string, string][];
      body: string | null;
    };
    const response = await fetch(target, { method, headers, body });
    const parsed = latest.current.parseResponse
      ? await latest.current.parseResponse(response)
      : ((await parseDefault(response)) as R);
    return latest.current.mapResult ? latest.current.mapResult(parsed) : (parsed as unknown as T);
  }, []);
  return usePromise(load, [request], {
    ...(execute === undefined ? {} : { execute }),
    ...(initialData === undefined ? {} : { initialData }),
    ...(onData ? { onData } : {}),
    ...(onError ? { onError } : {}),
  });
}

/** A value in the plugin's {@link LocalStorage}, loaded on mount. */
export function useLocalStorage<T extends StorageValue>(
  key: string,
  initialValue?: T,
): {
  value: T | undefined;
  setValue(value: T): Promise<void>;
  removeValue(): Promise<void>;
  isLoading: boolean;
} {
  const [value, setLocal] = useState<T | undefined>(initialValue);
  const [isLoading, setLoading] = useState(true);
  useEffect(() => {
    let current = true;
    LocalStorage.getItem<T>(key)
      .then((stored) => {
        if (!current) return;
        if (stored !== undefined) setLocal(stored);
        setLoading(false);
      })
      .catch((error: unknown) => {
        console.error(asError(error).message);
        if (current) setLoading(false);
      });
    return () => {
      current = false;
    };
  }, [key]);
  const setValue = useCallback(
    async (next: T) => {
      setLocal(next);
      await LocalStorage.setItem(key, next);
    },
    [key],
  );
  const removeValue = useCallback(async () => {
    setLocal(undefined);
    await LocalStorage.removeItem(key);
  }, [key]);
  return { value, setValue, removeValue, isLoading };
}

/** The plugin's and the command's preference values. */
export function usePreferences<T extends object = Record<string, unknown>>(): T {
  return useMemo(() => getPreferenceValues<T>(), []);
}

const stateCache = new Cache({ namespace: "state" });

/** Like `useState`, but the value is kept in the plugin's cache between runs. */
export function useCachedState<T>(
  key: string,
  initialValue: T,
): [T, (value: T | ((current: T) => T)) => void] {
  const [value, setValue] = useState<T>(() => {
    const cached = stateCache.get(key);
    if (cached === undefined) return initialValue;
    try {
      return JSON.parse(cached) as T;
    } catch {
      return initialValue;
    }
  });
  const set = useCallback(
    (next: T | ((current: T) => T)) => {
      setValue((current) => {
        const resolved = typeof next === "function" ? (next as (current: T) => T)(current) : next;
        stateCache.set(key, JSON.stringify(resolved));
        return resolved;
      });
    },
    [key],
  );
  return [value, set];
}
