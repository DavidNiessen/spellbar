import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  assets,
  checksumsFrom,
  committedManifests,
  homebrewCask,
  manifests,
  pkgbuild,
  scoopManifest,
  srcinfo,
  stalePaths,
  wingetManifests,
} from "./update-packaging.mjs";

const SUMS = {
  macArm: "a".repeat(64),
  macIntel: "b".repeat(64),
  windowsX64: "c".repeat(64),
  windowsArm: "d".repeat(64),
  debX64: "e".repeat(64),
  debArm: "f".repeat(64),
};

describe("update-packaging", () => {
  it("reads the checksums of the assets the manifests use from SHA256SUMS", () => {
    const names = assets("1.2.0");
    const text = [
      `${SUMS.macArm}  ${names.macArm}`,
      `${SUMS.macIntel}  ${names.macIntel}`,
      `${SUMS.windowsX64.toUpperCase()} *${names.windowsX64}`,
      `${SUMS.windowsArm}  ${names.windowsArm}`,
      `${SUMS.debX64}  ${names.debX64}`,
      `${SUMS.debArm}  ${names.debArm}`,
      `${"9".repeat(64)}  latest.json`,
    ].join("\n");
    assert.deepEqual(checksumsFrom(text, "1.2.0"), SUMS);
    assert.throws(() => checksumsFrom(text, "1.3.0"), /SHA256SUMS has no Spellbar_1.3.0/);
  });

  it("points every manifest at the release's files", () => {
    const cask = homebrewCask("1.2.0", SUMS);
    assert.match(cask, /version "1\.2\.0"/);
    assert.match(cask, new RegExp(`arm:\\s+"${SUMS.macArm}"`));
    assert.match(cask, /binary "#\{appdir\}\/Spellbar\.app\/Contents\/MacOS\/spellbar"/);

    const scoop = JSON.parse(scoopManifest("1.2.0", SUMS));
    assert.equal(
      scoop.architecture["64bit"].url,
      "https://github.com/DavidNiessen/spellbar/releases/download/v1.2.0/Spellbar_1.2.0_x64-setup.exe",
    );
    assert.equal(scoop.architecture.arm64.hash, SUMS.windowsArm);
    assert.ok(scoop.installer.script.some((line) => line.includes("package-manager")));

    const winget = wingetManifests("1.2.0", SUMS, "2027-01-15");
    const installer = winget["DavidNiessen.Spellbar.installer.yaml"];
    assert.match(installer, new RegExp(`InstallerSha256: ${SUMS.windowsX64.toUpperCase()}`));
    assert.match(installer, /ReleaseDate: 2027-01-15/);
    assert.match(winget["DavidNiessen.Spellbar.yaml"], /PackageVersion: 1\.2\.0/);

    const aur = pkgbuild("1.2.0", SUMS);
    assert.match(aur, /^pkgver=1\.2\.0$/m);
    assert.match(aur, new RegExp(`sha256sums_aarch64=\\('${SUMS.debArm}'\\)`));
    assert.match(aur, /releases\/download\/v\$\{pkgver\}\/Spellbar_\$\{pkgver\}_amd64\.deb/);
    assert.match(aur, /package-manager/);
    const info = srcinfo("1.2.0", SUMS);
    assert.match(info, /pkgver = 1\.2\.0/);
    assert.match(info, /Spellbar_1\.2\.0_arm64\.deb/);
    assert.match(info, new RegExp(`sha256sums_x86_64 = ${SUMS.debX64}`));
  });

  it("writes every file under packaging/", () => {
    assert.deepEqual(Object.keys(manifests("1.2.0", SUMS, "2027-01-15")).sort(), [
      "aur/.SRCINFO",
      "aur/PKGBUILD",
      "homebrew/spellbar.rb",
      "scoop/spellbar.json",
      "winget/DavidNiessen.Spellbar.installer.yaml",
      "winget/DavidNiessen.Spellbar.locale.en-US.yaml",
      "winget/DavidNiessen.Spellbar.yaml",
    ]);
  });

  it("keeps the committed manifests in step with the script", () => {
    assert.deepEqual(stalePaths(committedManifests()), []);
  });
});
