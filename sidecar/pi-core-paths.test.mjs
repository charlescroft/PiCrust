import test from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { comparePiVersionsDesc, piCoreNodeDirs } from "./pi-core-paths.mjs";

function makeInstallRoot({ currentVersion, releases }) {
  const root = mkdtempSync(join(tmpdir(), "picrust-pi-core-"));
  for (const version of releases) {
    mkdirSync(join(root, "releases", version, "node_modules"), { recursive: true });
  }
  if (currentVersion !== undefined) {
    writeFileSync(join(root, "current-version"), currentVersion);
  }
  return root;
}

function withRoot(root, entries) {
  // Materialize only the releases the test asked for, so ordering assertions
  // cannot accidentally pass on leftovers from another fixture.
  for (const version of entries) {
    mkdirSync(join(root, "releases", version, "node_modules"), { recursive: true });
  }
  return root;
}

test("comparePiVersionsDesc orders numerically, newest first", () => {
  assert.ok(comparePiVersionsDesc("1.10.2", "1.9.0") < 0);
  assert.ok(comparePiVersionsDesc("1.9.0", "1.10.2") > 0);
  assert.equal(comparePiVersionsDesc("1.8.0", "v1.8.0"), 0);
  assert.ok(comparePiVersionsDesc("2.0.0", "1.99.99") < 0);
});

test("piCoreNodeDirs puts the managed current release first, then newest releases", () => {
  const root = makeInstallRoot({ currentVersion: "1.8.0", releases: [] });
  withRoot(root, ["1.8.0", "1.9.0", "1.10.2"]);
  try {
    const dirs = piCoreNodeDirs({ env: { PI_MANAGED_INSTALL_ROOT: root, HOME: "/nonexistent" } });
    assert.deepEqual(dirs.slice(0, 3), [
      join(root, "releases", "1.8.0", "node_modules"),
      join(root, "releases", "1.10.2", "node_modules"),
      join(root, "releases", "1.9.0", "node_modules"),
    ]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("piCoreNodeDirs still works without a current-version file", () => {
  const root = makeInstallRoot({ currentVersion: undefined, releases: [] });
  withRoot(root, ["1.8.0"]);
  try {
    assert.deepEqual(piCoreNodeDirs({ env: { PI_MANAGED_INSTALL_ROOT: root, HOME: "/nonexistent" } }), [
      join(root, "releases", "1.8.0", "node_modules"),
    ]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("piCoreNodeDirs rejects a path-like current-version instead of escaping the install root", () => {
  const root = makeInstallRoot({ currentVersion: "../../etc", releases: [] });
  withRoot(root, ["1.8.0"]);
  try {
    const dirs = piCoreNodeDirs({ env: { PI_MANAGED_INSTALL_ROOT: root, HOME: "/nonexistent" } });
    assert.deepEqual(dirs, [join(root, "releases", "1.8.0", "node_modules")]);
    assert.ok(dirs.every((dir) => dir.startsWith(root)));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("piCoreNodeDirs falls back to ~/.pi/agent/install when the launcher env is absent", () => {
  const home = mkdtempSync(join(tmpdir(), "picrust-pi-home-"));
  const install = join(home, ".pi", "agent", "install");
  mkdirSync(join(install, "releases", "1.8.0", "node_modules"), { recursive: true });
  writeFileSync(join(install, "current-version"), "1.8.0\n");
  try {
    const dirs = piCoreNodeDirs({ env: { HOME: home } });
    assert.equal(dirs[0], join(install, "releases", "1.8.0", "node_modules"));
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("piCoreNodeDirs returns nothing when no install exists", () => {
  const home = mkdtempSync(join(tmpdir(), "picrust-pi-empty-"));
  try {
    assert.deepEqual(piCoreNodeDirs({ env: { HOME: home } }), []);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
