import { useId, useState } from "react";

/**
 * Temporary shell for the bar. The real search UI lands with milestone M1;
 * this keeps the app runnable end to end while the toolchain is set up.
 */
export function App() {
  const [query, setQuery] = useState("");
  const inputId = useId();

  return (
    <main className="bar">
      <label htmlFor={inputId} className="visually-hidden">
        Search
      </label>
      <input
        id={inputId}
        className="bar__input"
        placeholder="Search for apps and commands…"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        autoComplete="off"
        spellCheck={false}
      />
      <footer className="bar__footer">Glinto</footer>
    </main>
  );
}
