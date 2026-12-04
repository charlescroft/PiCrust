// Where to find the Pi core that the sidecar imports as an external dependency
// (`@earendil-works/pi-coding-agent`, plus the packages it re-exports).
//
// The packaged app deliberately ships no node_modules: api-sidecar.mjs builds
// its own ESM resolution fallback from a list of candidate directories. That
// list used to cover only global npm installs (`/opt/homebrew/lib/node_modules`,
// `/usr/local/lib/node_modules`, …), so a machine using Pi's *managed* install
// (`~/.pi/agent/install/releases/<version>/node_modules`, what `pi update`
// creates) resolved nothing, the sidecar died with ERR_MODULE_NOT_FOUND before
// it could listen, and the app showed only "Pi Agent: Disconnected".
//
// This module owns the managed-install half of that discovery and stays pure
// enough to unit-test: no network, no process state, fs and env injectable.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const defaultFs = { existsSync, readFileSync, readdirSync };

/** Release directory names are filesystem input: reject anything path-like. */
function isSafeVersionName(name) {
  return (
    typeof name === "string" &&
    name !== "" &&
    name !== "." &&
    name !== ".." &&
    !name.includes("/") &&
    !name.includes("\\") &&
    !name.includes("\0")
  );
}

/**
 * Newest-first ordering for Pi release directory names ("1.8.0", "v1.10.2",
 * "1.9.0-beta.1"). Numeric segments compare numerically so 1.10 sorts after
 * 1.9; anything non-numeric is compared as text and never wins by accident.
 */
export function comparePiVersionsDesc(a, b) {
  const pa = String(a).replace(/^v/, "").split(/[.+-]/);
  const pb = String(b).replace(/^v/, "").split(/[.+-]/);
  const len = Math.max(pa.length, pb.length);
  for (let i = 0; i < len; i += 1) {
    const sa = pa[i] ?? "";
    const sb = pb[i] ?? "";
    const na = Number(sa);
    const nb = Number(sb);
    const aNumeric = sa !== "" && Number.isFinite(na);
    const bNumeric = sb !== "" && Number.isFinite(nb);
    if (aNumeric && bNumeric) {
      if (na !== nb) return nb - na;
      continue;
    }
    if (sa !== sb) return sb.localeCompare(sa);
  }
  return 0;
}

function readTrim(file, fs) {
  try {
    return String(fs.readFileSync(file, "utf8")).trim();
  } catch {
    return "";
  }
}

function listReleaseNames(root, fs) {
  try {
    return fs
      .readdirSync(join(root, "releases"), { withFileTypes: true })
      .filter(
        (entry) =>
          (entry.isDirectory() || entry.isSymbolicLink()) && isSafeVersionName(entry.name),
      )
      .map((entry) => entry.name)
      .sort(comparePiVersionsDesc);
  } catch {
    return [];
  }
}

/**
 * Node module roots for Pi's managed installation, existing ones only.
 *
 * Order: the version named by `current-version` (what the launcher runs), then
 * the remaining releases newest-first, then the node distribution the installer
 * manages (some installs keep global packages there).
 */
export function piCoreNodeDirs(options = {}) {
  const env = options.env ?? process.env;
  const fs = options.fs ?? defaultFs;
  const home = options.home ?? env.HOME ?? env.USERPROFILE ?? homedir();

  const installRoots = [];
  const pushRoot = (root) => {
    if (root && !installRoots.includes(root)) installRoots.push(root);
  };
  // The pi launcher exports this; GUI-launched apps inherit nothing, hence the
  // ~/.pi/agent fallback below.
  pushRoot(env.PI_MANAGED_INSTALL_ROOT);
  pushRoot(join(home, ".pi", "agent", "install"));

  const dirs = [];
  const pushDir = (dir) => {
    if (dir && !dirs.includes(dir)) dirs.push(dir);
  };

  for (const root of installRoots) {
    const current = readTrim(join(root, "current-version"), fs);
    if (isSafeVersionName(current)) {
      pushDir(join(root, "releases", current, "node_modules"));
    }
    for (const version of listReleaseNames(root, fs)) {
      pushDir(join(root, "releases", version, "node_modules"));
    }
  }

  // `pi` bundles its own Node distribution when installed by the managed
  // installer; a globally installed package there is still reachable.
  const dataHome = env.XDG_DATA_HOME || join(home, ".local", "share");
  pushDir(join(dataHome, "pi-node", "current", "lib", "node_modules"));
  pushDir(join(dataHome, "pi-node", "current", "node_modules"));
  if (env.LOCALAPPDATA) {
    pushDir(join(env.LOCALAPPDATA, "pi-node", "current", "node_modules"));
  }

  return dirs.filter((dir) => {
    try {
      return fs.existsSync(dir);
    } catch {
      return false;
    }
  });
}
