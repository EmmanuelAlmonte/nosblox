import fs from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const IGNORED_DIRECTORY_NAMES = new Set([".git", "node_modules"]);
const HELP_TEXT = `Combine selected project files into a single text file.

Usage:
  node src/scripts/combine-files.js --output <file> <path> [more-paths...]

Options:
  -o, --output <file>   Write the combined result to this file.
  -x, --exclude <path>  Skip this file or directory. May be used multiple times.
  -h, --help            Show this help text.

Notes:
  - Files and directories can be mixed in the input list.
  - Directories are scanned recursively in stable sorted order.
  - Duplicate files are removed automatically.
  - Binary files are skipped.

Examples:
  node src/scripts/combine-files.js --output combined-src.txt src
  node src/scripts/combine-files.js --output selected.txt src/server.js src/workflows public/app
`;

class CliUsageError extends Error {
  constructor(message) {
    super(message);
    this.name = "CliUsageError";
  }
}

export function parseCliArgs(argv, cwd = process.cwd()) {
  const inputPaths = [];
  const excludePaths = [];
  let outputPath = null;
  let showHelp = false;

  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "-h" || arg === "--help") {
      showHelp = true;
      continue;
    }
    if (arg === "-o" || arg === "--output") {
      outputPath = resolveRequiredValue(argv, index, arg, cwd);
      index += 1;
      continue;
    }
    if (arg === "-x" || arg === "--exclude") {
      excludePaths.push(resolveRequiredValue(argv, index, arg, cwd));
      index += 1;
      continue;
    }
    if (arg.startsWith("-")) {
      throw new CliUsageError(`Unknown option: ${arg}`);
    }
    inputPaths.push(path.resolve(cwd, arg));
  }

  if (showHelp) {
    return {
      showHelp: true,
      cwd,
    };
  }

  if (!outputPath) {
    throw new CliUsageError("Missing required --output <file> option.");
  }
  if (inputPaths.length === 0) {
    throw new CliUsageError("Provide at least one file or directory to combine.");
  }

  return {
    showHelp: false,
    cwd,
    inputPaths,
    excludePaths,
    outputPath,
  };
}

export async function combineFiles(options) {
  const { files, skippedBinary } = await collectInputFiles(options);
  if (files.length === 0) {
    throw new Error("No text files matched the provided inputs.");
  }

  const labels = files.map((filePath) => toDisplayPath(options.cwd, filePath));
  const sections = [];

  for (let index = 0; index < files.length; index += 1) {
    const filePath = files[index];
    const label = labels[index];
    const content = await fs.readFile(filePath, "utf8");
    sections.push(
      `===== BEGIN FILE: ${label} =====\n${ensureTrailingNewline(content)}===== END FILE: ${label} =====`
    );
  }

  return {
    outputPath: options.outputPath,
    files: labels,
    skippedBinary: skippedBinary.map((filePath) => toDisplayPath(options.cwd, filePath)),
    content: `${sections.join("\n\n")}\n`,
  };
}

export async function collectInputFiles(options) {
  const seen = new Set();
  const files = [];
  const skippedBinary = [];
  const excludedPaths = [...(options.excludePaths ?? []), options.outputPath].map((entry) =>
    path.resolve(entry)
  );

  for (const inputPath of options.inputPaths) {
    await visitPath(path.resolve(inputPath), {
      isDirectInput: true,
      excludedPaths,
      files,
      seen,
      skippedBinary,
    });
  }

  files.sort((left, right) =>
    toDisplayPath(options.cwd, left).localeCompare(toDisplayPath(options.cwd, right))
  );

  return {
    files,
    skippedBinary,
  };
}

export async function runCli(
  argv = process.argv.slice(2),
  {
    cwd = process.cwd(),
    stdout = process.stdout,
    stderr = process.stderr,
  } = {}
) {
  try {
    const options = parseCliArgs(argv, cwd);
    if (options.showHelp) {
      stdout.write(HELP_TEXT);
      return 0;
    }

    const result = await combineFiles(options);
    await fs.mkdir(path.dirname(result.outputPath), { recursive: true });
    await fs.writeFile(result.outputPath, result.content, "utf8");

    stdout.write(
      `Combined ${result.files.length} file${result.files.length === 1 ? "" : "s"} into ${toDisplayPath(cwd, result.outputPath)}.\n`
    );
    if (result.skippedBinary.length > 0) {
      stderr.write(
        `Skipped ${result.skippedBinary.length} binary file${result.skippedBinary.length === 1 ? "" : "s"}: ${result.skippedBinary.join(", ")}\n`
      );
    }
    return 0;
  } catch (error) {
    if (error instanceof CliUsageError) {
      stderr.write(`${error.message}\n\n${HELP_TEXT}`);
      return 1;
    }
    stderr.write(`Failed to combine files: ${error.message}\n`);
    return 1;
  }
}

async function visitPath(filePath, state) {
  let stats;
  try {
    stats = await fs.lstat(filePath);
  } catch (error) {
    if (error?.code === "ENOENT") {
      throw new Error(`Path does not exist: ${filePath}`);
    }
    throw error;
  }

  if (stats.isSymbolicLink()) {
    return;
  }
  if (stats.isDirectory()) {
    if (!state.isDirectInput && IGNORED_DIRECTORY_NAMES.has(path.basename(filePath))) {
      return;
    }
    if (matchesAnyExcludedPath(filePath, state.excludedPaths)) {
      return;
    }

    const entries = await fs.readdir(filePath, { withFileTypes: true });
    entries.sort((left, right) => left.name.localeCompare(right.name));
    for (const entry of entries) {
      await visitPath(path.join(filePath, entry.name), {
        ...state,
        isDirectInput: false,
      });
    }
    return;
  }
  if (!stats.isFile()) {
    return;
  }
  if (matchesAnyExcludedPath(filePath, state.excludedPaths)) {
    return;
  }

  const key = normalizePathKey(filePath);
  if (state.seen.has(key)) {
    return;
  }

  const buffer = await fs.readFile(filePath);
  if (isProbablyBinary(buffer)) {
    state.skippedBinary.push(filePath);
    return;
  }

  state.seen.add(key);
  state.files.push(filePath);
}

function resolveRequiredValue(argv, index, flag, cwd) {
  const value = argv[index + 1];
  if (!value || value.startsWith("-")) {
    throw new CliUsageError(`Missing value for ${flag}.`);
  }
  return path.resolve(cwd, value);
}

function matchesAnyExcludedPath(filePath, excludedPaths) {
  return excludedPaths.some((excludedPath) => isSameOrDescendant(filePath, excludedPath));
}

function isSameOrDescendant(filePath, parentPath) {
  const relative = path.relative(parentPath, filePath);
  return relative === "" || (!relative.startsWith("..") && !path.isAbsolute(relative));
}

function normalizePathKey(filePath) {
  const normalized = path.resolve(filePath);
  return process.platform === "win32" ? normalized.toLowerCase() : normalized;
}

function ensureTrailingNewline(value) {
  return value.endsWith("\n") ? value : `${value}\n`;
}

function toDisplayPath(cwd, filePath) {
  const relative = path.relative(cwd, filePath);
  const display =
    relative && !relative.startsWith("..") && !path.isAbsolute(relative) ? relative : path.resolve(filePath);
  return display.replaceAll("\\", "/");
}

function isProbablyBinary(buffer) {
  const sample = buffer.subarray(0, 8000);
  if (sample.includes(0)) {
    return true;
  }

  let suspiciousBytes = 0;
  for (const byte of sample) {
    if (byte === 9 || byte === 10 || byte === 13) {
      continue;
    }
    if (byte < 32 || byte === 127) {
      suspiciousBytes += 1;
    }
  }
  return sample.length > 0 && suspiciousBytes / sample.length > 0.3;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const exitCode = await runCli();
  if (exitCode !== 0) {
    process.exitCode = exitCode;
  }
}
