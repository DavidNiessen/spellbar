import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  archOf,
  assetName,
  latestJson,
  platformOf,
  releaseConfig,
  sha256Sums,
  updaterKeys,
} from "./release-assets.mjs";

const KEY = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk=";

describe("release-assets", () => {
  it("reads the platform of a target triple", () => {
    assert.deepEqual(platformOf("aarch64-apple-darwin"), { os: "macos", arch: "aarch64" });
    assert.deepEqual(platformOf("x86_64-pc-windows-msvc"), { os: "windows", arch: "x86_64" });
    assert.deepEqual(platformOf("aarch64-unknown-linux-gnu"), { os: "linux", arch: "aarch64" });
    assert.throws(() => platformOf("riscv64gc-unknown-linux-gnu"), /architecture/);
  });

  it("builds each platform's bundles, with updater artifacts only when signed", () => {
    const mac = releaseConfig({ target: "aarch64-apple-darwin", updater: true, pubkey: KEY });
    assert.deepEqual(mac.bundle, {
      createUpdaterArtifacts: true,
      targets: ["app", "dmg"],
      macOS: { signingIdentity: "-" },
    });
    const signedMac = releaseConfig({
      target: "x86_64-apple-darwin",
      updater: false,
      pubkey: "",
      appleCertificate: true,
    });
    assert.deepEqual(signedMac.bundle, { createUpdaterArtifacts: false, targets: ["app", "dmg"] });

    const arm = releaseConfig({ target: "aarch64-pc-windows-msvc", updater: false, pubkey: "" });
    assert.deepEqual(arm.bundle.targets, ["nsis"]);
    const linux = releaseConfig({
      target: "x86_64-unknown-linux-gnu",
      updater: false,
      pubkey: "",
      gpu: "vulkan",
    });
    assert.deepEqual(linux.bundle.targets, ["appimage", "deb", "rpm"]);
    assert.deepEqual(linux.bundle.linux.deb.depends, ["libvulkan1"]);
  });

  it("refuses to sign updates the app could not check", () => {
    assert.throws(
      () => releaseConfig({ target: "x86_64-unknown-linux-gnu", updater: true, pubkey: " " }),
      /pubkey/,
    );
  });

  it("signs Windows builds with Trusted Signing or a certificate", () => {
    const trusted = releaseConfig({
      target: "x86_64-pc-windows-msvc",
      updater: false,
      pubkey: "",
      windowsSigning: "trusted-signing",
      trustedSigning: {
        endpoint: "https://weu.codesigning.azure.net",
        account: "spellbar",
        profile: "release",
      },
    });
    assert.equal(
      trusted.bundle.windows.signCommand,
      "trusted-signing-cli -e https://weu.codesigning.azure.net -a spellbar -c release -d Spellbar %1",
    );
    assert.deepEqual(trusted.bundle.targets, ["nsis", "msi"]);
    const certificate = releaseConfig({
      target: "x86_64-pc-windows-msvc",
      updater: false,
      pubkey: "",
      windowsSigning: "certificate",
      certificateThumbprint: "ABC123",
    });
    assert.equal(certificate.bundle.windows.certificateThumbprint, "ABC123");
    assert.throws(
      () =>
        releaseConfig({
          target: "x86_64-pc-windows-msvc",
          updater: false,
          pubkey: "",
          windowsSigning: "trusted-signing",
        }),
      /Trusted Signing/,
    );
  });

  it("names the assets a build uploads", () => {
    assert.equal(
      assetName("Spellbar.app.tar.gz", "aarch64-apple-darwin", "0.2.0"),
      "Spellbar_0.2.0_aarch64.app.tar.gz",
    );
    assert.equal(
      assetName("Spellbar.app.tar.gz.sig", "x86_64-apple-darwin", "0.2.0"),
      "Spellbar_0.2.0_x64.app.tar.gz.sig",
    );
    assert.equal(
      assetName("Spellbar_0.2.0_x64.dmg", "x86_64-apple-darwin", "0.2.0"),
      "Spellbar_0.2.0_x64.dmg",
    );
    assert.equal(
      assetName("Spellbar_0.2.0_x64_en-US.msi.sig", "x86_64-pc-windows-msvc", "0.2.0"),
      "Spellbar_0.2.0_x64_en-US.msi.sig",
    );
    assert.equal(
      assetName("Spellbar-0.2.0-1.x86_64.rpm", "x86_64-unknown-linux-gnu", "0.2.0"),
      "Spellbar-0.2.0-1.x86_64.rpm",
    );
    assert.equal(assetName("Spellbar", "x86_64-unknown-linux-gnu", "0.2.0"), null);
    assert.equal(assetName("bundle_dmg.sh", "aarch64-apple-darwin", "0.2.0"), null);
  });

  it("maps update packages to the updater's platform keys", () => {
    assert.equal(archOf("Spellbar_0.2.0_arm64-setup.exe"), "aarch64");
    assert.equal(archOf("Spellbar_0.2.0_amd64.deb"), "x86_64");
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_aarch64.app.tar.gz"), [
      "darwin-aarch64-app",
      "darwin-aarch64",
    ]);
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_x64-setup.exe"), [
      "windows-x86_64-nsis",
      "windows-x86_64",
    ]);
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_x64_en-US.msi"), ["windows-x86_64-msi"]);
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_aarch64.AppImage"), [
      "linux-aarch64-appimage",
      "linux-aarch64",
    ]);
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_arm64.deb"), ["linux-aarch64-deb"]);
    assert.deepEqual(updaterKeys("Spellbar-0.2.0-1.x86_64.rpm"), ["linux-x86_64-rpm"]);
    assert.deepEqual(updaterKeys("Spellbar_0.2.0_x64.dmg"), []);
  });

  it("writes the update manifest the updater reads", () => {
    const manifest = latestJson({
      version: "0.2.0",
      tag: "v0.2.0",
      notes: "## Features",
      pubDate: "2026-12-13T10:00:00Z",
      repository: "acme/spellbar",
      signatures: new Map([
        ["Spellbar_0.2.0_x64-setup.exe", "sig-nsis\n"],
        ["Spellbar_0.2.0_aarch64.app.tar.gz", "sig-mac"],
      ]),
      sizes: new Map([["Spellbar_0.2.0_x64-setup.exe", 18_500_000]]),
    });
    assert.deepEqual(manifest, {
      version: "0.2.0",
      notes: "## Features",
      pub_date: "2026-12-13T10:00:00Z",
      platforms: {
        "darwin-aarch64": {
          signature: "sig-mac",
          url: "https://github.com/acme/spellbar/releases/download/v0.2.0/Spellbar_0.2.0_aarch64.app.tar.gz",
        },
        "darwin-aarch64-app": {
          signature: "sig-mac",
          url: "https://github.com/acme/spellbar/releases/download/v0.2.0/Spellbar_0.2.0_aarch64.app.tar.gz",
        },
        "windows-x86_64": {
          signature: "sig-nsis",
          url: "https://github.com/acme/spellbar/releases/download/v0.2.0/Spellbar_0.2.0_x64-setup.exe",
          size: 18_500_000,
        },
        "windows-x86_64-nsis": {
          signature: "sig-nsis",
          url: "https://github.com/acme/spellbar/releases/download/v0.2.0/Spellbar_0.2.0_x64-setup.exe",
          size: 18_500_000,
        },
      },
    });
    assert.throws(
      () =>
        latestJson({
          version: "0.2.0",
          tag: "v0.2.0",
          notes: "",
          pubDate: "",
          signatures: new Map(),
        }),
      /no signed update packages/,
    );
  });

  it("writes checksums sha256sum can check", () => {
    assert.equal(
      sha256Sums([
        { name: "b.deb", sha256: "22" },
        { name: "a.dmg", sha256: "11" },
      ]),
      "11  a.dmg\n22  b.deb\n",
    );
  });
});
