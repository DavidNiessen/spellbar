# Hooks

`@spellbar/api` has hooks for the work plugins do most. They are plain React hooks: the view
renders again whenever their state changes, also after the command returned.

## usePromise

Runs an async function when the view opens and whenever its arguments change, and keeps the
result. Results of loads overtaken by newer ones are dropped.

```tsx
const { data, isLoading, error, revalidate } = usePromise(
  async (query: string) => search(query),
  [searchText],
);
return <List isLoading={isLoading} onSearchTextChange={setSearchText}>…</List>;
```

Options: `execute: false` waits (for loads that need input first), `initialData`,
`onData` and `onError`. `mutate(data)` replaces the data without loading, for optimistic
updates.

## useFetch

`usePromise` for one URL, through the SDK's `fetch` (the host needs to be in
`capabilities.network`). Responses are parsed as JSON or text; a status that is not OK is an
error.

```tsx
const { data } = useFetch<Repo[]>("https://api.github.com/users/octocat/repos", {
  headers: { Accept: "application/vnd.github+json" },
});
```

`parseResponse` parses differently, `mapResult` keeps only what you need.

## useAI

Asks the model (the `ai` capability) when the view opens and whenever the prompt changes, and
renders the answer as it arrives.

```tsx
const { data, isLoading, error, revalidate } = useAI(`Summarise:\n${text}`, {
  system: "Answer in two sentences.",
});
return <Detail markdown={data} isLoading={isLoading} />;
```

Options: `system`, `creativity` (0 to 2) and `execute: false` to wait. Leaving the view
stops the answer.

## useLocalStorage

A value in the plugin's [`LocalStorage`](apis.md#storage), loaded when the view opens:

```tsx
const { value = "[]", setValue, isLoading } = useLocalStorage<string>("todos", "[]");
```

## useCachedState

Like `useState`, but kept in the plugin's cache between runs, so the view opens with what it
showed last time while fresh data loads.

```tsx
const [filter, setFilter] = useCachedState("filter", "all");
```

## usePreferences

The plugin's and the command's preference values, by name (see
[the manifest](manifest.md#preferences)).

```tsx
const { token } = usePreferences<{ token: string }>();
```

## useNavigation

`push(<View />)` opens another view on the bar, `pop()` goes back.

All signatures are in the [API reference](https://davidniessen.github.io/spellbar/docs/api/).
