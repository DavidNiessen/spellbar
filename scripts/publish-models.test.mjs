import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";
import {
  assetName,
  MAX_ASSET,
  parseLicenseArgument,
  parseModelArgument,
  RELEASES_PREFIX,
  updateManifest,
} from "./publish-models.mjs";

const manifest = JSON.parse(
  readFileSync(join(import.meta.dirname, "..", "models", "manifest.json"), "utf8"),
);

describe("publish-models", () => {
  it("reads model and licence arguments", () => {
    assert.deepEqual(parseModelArgument("chat-small=/m/a.gguf"), {
      id: "chat-small",
      paths: ["/m/a.gguf"],
    });
    assert.deepEqual(parseModelArgument("big=/m/1.gguf, /m/2.gguf").paths, [
      "/m/1.gguf",
      "/m/2.gguf",
    ]);
    assert.throws(() => parseModelArgument("chat-small"), /id=path/);
    assert.deepEqual(parseLicenseArgument("LICENSE.txt=/m/LICENSE"), {
      name: "LICENSE.txt",
      path: "/m/LICENSE",
    });
  });

  it("names split parts like llama.cpp expects", () => {
    const entry = { id: "chat-large", quantization: "Q4_K_M" };
    assert.equal(assetName(entry, 0, 1), "chat-large.Q4_K_M.gguf");
    assert.equal(assetName(entry, 1, 3), "chat-large.Q4_K_M-00002-of-00003.gguf");
    assert.ok(MAX_ASSET < 2 * 1024 ** 3);
  });

  it("points every file at the new release with the measured sizes and checksums", () => {
    const sha = "ab".repeat(32);
    const next = updateManifest(
      manifest,
      "models-2027.01",
      new Map([["chat-mini", [{ size: 42, sha256: sha }]]]),
    );
    assert.equal(next.release, "models-2027.01");
    const mini = next.models.find((entry) => entry.id === "chat-mini");
    assert.deepEqual(mini.files, [
      {
        name: "chat-mini.Q4_K_M.gguf",
        size: 42,
        sha256: sha,
        url: `${RELEASES_PREFIX}models-2027.01/chat-mini.Q4_K_M.gguf`,
      },
    ]);
    assert.ok(mini.licenseUrl.startsWith(`${RELEASES_PREFIX}models-2027.01/`));
    // A model that was not measured keeps its files, in the new release.
    const small = next.models.find((entry) => entry.id === "chat-small");
    const before = manifest.models.find((entry) => entry.id === "chat-small");
    assert.equal(small.files[0].sha256, before.files[0].sha256);
    assert.ok(small.files[0].url.startsWith(`${RELEASES_PREFIX}models-2027.01/`));
  });

  it("refuses unknown models and release names", () => {
    assert.throws(() => updateManifest(manifest, "v1", new Map()), /models-YYYY\.MM/);
    assert.throws(
      () => updateManifest(manifest, "models-2027.01", new Map([["nope", []]])),
      /no model "nope"/,
    );
  });
});
