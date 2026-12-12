import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, expect, it } from "vitest";
import { blake2b } from "./blake2b";
import { manifest, tempFolder } from "./fixtures.test-utils";
import type { Capabilities } from "./manifest";
import {
  buildCatalogue,
  CATALOGUE_FILE,
  checkMarketplace,
  MARKETPLACE_FILE,
  repositoryPath,
  widened,
} from "./marketplace";
import {
  generateKey,
  publicKeyFile,
  readSecretKey,
  secretKeyFile,
  signData,
  verifyData,
} from "./minisign";
import { readZip, writeZip } from "./zip";

function write(root: string, files: Record<string, string | object | Buffer>): void {
  for (const [path, content] of Object.entries(files)) {
    const target = join(root, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(
      target,
      typeof content === "string" || Buffer.isBuffer(content)
        ? content
        : `${JSON.stringify(content, null, 2)}\n`,
    );
  }
}

/** A built plugin (committed dist/) at `prefix` inside a marketplace folder. */
function builtPlugin(prefix: string, overrides: Record<string, unknown> = {}) {
  return {
    [`${prefix}/spellbar.json`]: manifest({
      icon: "assets/icon.png",
      categories: ["productivity"],
      capabilities: { clipboard: ["write"] },
      ...overrides,
    }),
    [`${prefix}/dist/todos.js`]: "export default function Command() { return null; }\n",
    [`${prefix}/src/todos.tsx`]: "export default function Command() { return null; }\n",
    [`${prefix}/assets/icon.png`]: Buffer.from("png"),
    [`${prefix}/README.md`]: "# Todo\n",
    [`${prefix}/metadata/1.png`]: Buffer.from("shot"),
  };
}

const sha256 = (data: Uint8Array) => createHash("sha256").update(data).digest("hex");

describe("BLAKE2b", () => {
  it("matches the reference values and Node's 512-bit hash", () => {
    expect(blake2b(Buffer.from("abc")).toString("hex")).toBe(
      "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
    );
    expect(blake2b(Buffer.alloc(0), 32).toString("hex")).toBe(
      "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8",
    );
    for (const size of [0, 1, 127, 128, 129, 300]) {
      const data = Buffer.alloc(size, size % 251);
      expect(blake2b(data).toString("hex")).toBe(
        createHash("blake2b512").update(data).digest("hex"),
      );
    }
  });
});

describe("minisign", () => {
  it("signs and verifies, and keys round-trip", () => {
    const key = generateKey();
    const again = readSecretKey(secretKeyFile(key));
    expect(again).toEqual(key);
    const data = Buffer.from("catalogue");
    const signature = signData(again, data, '{"catalogue":1}');
    expect(verifyData(publicKeyFile(key), data, signature)).toBe('{"catalogue":1}');
    expect(() => verifyData(publicKeyFile(key), Buffer.from("other"), signature)).toThrow(
      /does not match/,
    );
    const tampered = signature.replace('{"catalogue":1}', '{"catalogue":2}');
    expect(() => verifyData(publicKeyFile(key), data, tampered)).toThrow(/trusted comment/);
    expect(() => verifyData(publicKeyFile(generateKey()), data, signature)).toThrow(/another key/);
    expect(() => signData(key, data, "two\nlines")).toThrow(/one line/);
  });

  it("refuses damaged and encrypted secret keys", () => {
    const text = secretKeyFile(generateKey());
    const bytes = Buffer.from(text.split("\n")[1] as string, "base64");
    const damaged = Buffer.from(bytes);
    damaged[100] = (damaged[100] as number) ^ 1;
    expect(() => readSecretKey(damaged.toString("base64"))).toThrow(/checksum/);
    const encrypted = Buffer.from(bytes);
    encrypted.write("Sc", 2);
    expect(() => readSecretKey(encrypted.toString("base64"))).toThrow(/encrypted/);
  });
});

describe("marketplace check", () => {
  it("accepts a valid marketplace", () => {
    const root = tempFolder();
    write(root, {
      ...builtPlugin("plugins/todo"),
      [MARKETPLACE_FILE]: {
        name: "acme-tools",
        title: "Acme Tools",
        owner: { name: "Acme" },
        plugins: [{ id: "acme.todo", source: "./plugins/todo", maintainers: ["octo-dev"] }],
      },
    });
    const { manifest: found, problems } = checkMarketplace(root);
    expect(problems.filter((problem) => problem.severity === "error")).toEqual([]);
    expect(found?.plugins?.length).toBe(1);
  });

  it.each([
    [{ name: "Acme Tools" }, "name"],
    [{ plugins: [{ id: "acme.todo", source: "../outside" }] }, "plugins[0].source"],
    [{ plugins: [{ id: "acme.other", source: "./plugins/todo" }] }, "plugins[0].id"],
    [
      {
        plugins: [
          { id: "acme.todo", source: "./plugins/todo" },
          { id: "acme.todo", source: "./plugins/todo" },
        ],
      },
      "plugins[1].id",
    ],
    [
      { plugins: [{ id: "acme.x", source: { type: "github", repo: "acme/x", ref: "v1" } }] },
      "plugins[0].source",
    ],
    [{ owner: { name: "Acme" }, colour: "red" }, ""],
    [
      { plugins: [{ id: "acme.todo", source: "./plugins/todo", maintainers: ["@octo"] }] },
      "plugins[0].maintainers[0]",
    ],
  ])("reports %j at %s", (overrides, path) => {
    const root = tempFolder();
    write(root, {
      ...builtPlugin("plugins/todo"),
      [MARKETPLACE_FILE]: {
        name: "acme-tools",
        title: "Acme Tools",
        owner: { name: "Acme" },
        plugins: [],
        ...overrides,
      },
    });
    const { problems } = checkMarketplace(root);
    expect(problems.map((problem) => problem.path ?? "")).toContain(path);
  });

  it("checks repository paths like the app", () => {
    expect(repositoryPath("./plugins/a/")).toBe("plugins/a");
    expect(repositoryPath(".")).toBe("");
    for (const bad of ["../a", "/a", "a/../b", "a//b", "C:\\a"]) {
      expect(repositoryPath(bad)).toBeNull();
    }
  });
});

describe("marketplace build", () => {
  function marketplaceWithBundle(): string {
    const root = tempFolder();
    const bundle = writeZip([
      { name: "spellbar.json", data: Buffer.from(JSON.stringify(manifest({ id: "acme.packed" }))) },
      { name: "dist/todos.js", data: Buffer.from("export default () => null;\n") },
    ]);
    write(root, {
      ...builtPlugin("plugins/todo"),
      "bundles/acme.packed-1.0.0.spellbar": bundle,
      [MARKETPLACE_FILE]: {
        name: "acme-tools",
        title: "Acme Tools",
        owner: { name: "Acme" },
        plugins: [
          { id: "acme.todo", source: "./plugins/todo", featured: true, categories: ["web"] },
          {
            id: "acme.packed",
            source: {
              type: "bundle",
              url: "bundles/acme.packed-1.0.0.spellbar",
              sha256: sha256(bundle),
            },
          },
        ],
        revoked: [{ id: "acme.todo", versions: "<1.0.0", reason: "Broken." }],
      },
    });
    return root;
  }

  it("packs, hashes, signs and attests every plugin", async () => {
    const root = marketplaceWithBundle();
    const out = join(tempFolder(), "site");
    const key = generateKey();
    const catalogue = await buildCatalogue(root, {
      out,
      build: false,
      key,
      repository: "https://github.com/acme/tools",
      commit: "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c",
      generated: "2026-12-12T10:00:00Z",
    });
    expect(catalogue.plugins.map((entry) => entry.id)).toEqual(["acme.todo", "acme.packed"]);
    const [todo] = catalogue.plugins;
    expect(todo?.featured).toBe(true);
    expect(todo?.categories).toEqual(["productivity", "web"]);
    expect(todo?.icon).toBe("assets/acme.todo/icon.png");
    expect(todo?.screenshots).toEqual(["assets/acme.todo/screenshot-1.png"]);
    expect(catalogue.revoked).toHaveLength(1);

    const archive = readFileSync(join(out, todo?.package?.url as string));
    expect(sha256(archive)).toBe(todo?.package?.sha256);
    const names = readZip(archive).map((entry) => entry.name);
    expect(names).toContain("dist/todos.js");
    expect(names).not.toContain("src/todos.tsx");
    const attestation = verifyData(
      publicKeyFile(key),
      archive,
      readFileSync(join(out, todo?.package?.attestation as string), "utf8"),
    );
    expect(JSON.parse(attestation)).toMatchObject({
      attestation: 1,
      id: "acme.todo",
      version: "1.0.0",
      sha256: todo?.package?.sha256,
      path: "plugins/todo",
      commit: "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c",
    });
    const index = readFileSync(join(out, CATALOGUE_FILE));
    const statement = verifyData(
      publicKeyFile(key),
      index,
      readFileSync(join(out, `${CATALOGUE_FILE}.minisig`), "utf8"),
    );
    expect(JSON.parse(statement)).toEqual({
      catalogue: 1,
      name: "acme-tools",
      generated: "2026-12-12T10:00:00Z",
    });
  });

  it("is reproducible", async () => {
    const root = marketplaceWithBundle();
    const options = { build: false, key: null, generated: "2026-12-12T10:00:00Z" } as const;
    const first = join(tempFolder(), "a");
    const second = join(tempFolder(), "b");
    await buildCatalogue(root, { ...options, out: first });
    await buildCatalogue(root, { ...options, out: second });
    expect(readFileSync(join(first, CATALOGUE_FILE), "utf8")).toBe(
      readFileSync(join(second, CATALOGUE_FILE), "utf8"),
    );
  });

  it("refuses a bundle whose checksum does not match", async () => {
    const root = marketplaceWithBundle();
    const file = join(root, MARKETPLACE_FILE);
    const text = readFileSync(file, "utf8").replace(
      /"sha256": "[0-9a-f]+"/,
      `"sha256": "${"0".repeat(64)}"`,
    );
    writeFileSync(file, text);
    await expect(
      buildCatalogue(root, { out: join(tempFolder(), "out"), build: false, key: null }),
    ).rejects.toThrow(/SHA-256/);
  });
});

describe("capability diff", () => {
  it.each([
    [{}, { clipboard: ["write"] }, ["clipboard"]],
    [{ network: ["a.com"] }, { network: ["a.com", "b.com"] }, ["network"]],
    [{ network: ["a.com", "b.com"] }, { network: ["a.com"] }, []],
    [{ ai: true }, { ai: true, notifications: true }, ["notifications"]],
    [{ shell: [{ cmd: "git" }] }, { shell: [{ cmd: "git", args: ".*" }] }, ["shell"]],
  ])("%j → %j widens %j", (before, after, expected) => {
    expect(widened(before as Capabilities, after as Capabilities)).toEqual(expected);
  });
});
