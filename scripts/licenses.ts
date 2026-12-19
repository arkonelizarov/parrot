/**
 * Collects the license texts of everything inside Parrot for the Mac into one file
 * that ships with it. Run it when a library was added or updated; --check only
 * compares. Usage: bun scripts/licenses.ts [--check]
 */
import { execFileSync } from "node:child_process";
import {
  existsSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const OUT = join(ROOT, "src-tauri/resources/THIRD-PARTY-LICENSES.txt");

interface Part {
  name: string;
  version: string;
  license: string;
  authors: string[];
  repository: string | null;
  folder: string;
  /** Has the sources of other people's C and C++ in it. */
  nested: boolean;
}

const isLicense = (file: string) =>
  /^(licen[sc]e|copying|notice|unlicense)/i.test(file) &&
  !/\.(rs|ts|js|py|json|toml)$/i.test(file);

const licenseFiles = (folder: string, nested: boolean): string[] =>
  readdirSync(folder, { withFileTypes: true })
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .flatMap((entry) => {
      const path = join(folder, entry.name);
      if (isLicense(entry.name) && statSync(path).isFile()) return [path];
      return nested && entry.isDirectory() ? licenseFiles(path, true) : [];
    });

/** The libraries of the Rust side, without those only the build uses. */
const crates = (): Part[] => {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      [
        "metadata",
        "--format-version=1",
        "--locked",
        "--filter-platform=aarch64-apple-darwin",
      ],
      { cwd: join(ROOT, "src-tauri"), maxBuffer: 1 << 28 },
    ).toString(),
  );
  const packages = new Map<string, any>(
    metadata.packages.map((p: any) => [p.id, p]),
  );
  const nodes = new Map<string, any>(
    metadata.resolve.nodes.map((n: any) => [n.id, n]),
  );
  const found = new Set<string>();
  const visit = (id: string) => {
    const isMacro = packages
      .get(id)
      .targets.some((t: any) => t.kind.includes("proc-macro"));
    if (found.has(id) || isMacro) return;
    found.add(id);
    for (const dep of nodes.get(id).deps)
      if (dep.dep_kinds.some((k: any) => k.kind === null)) visit(dep.pkg);
  };
  visit(metadata.resolve.root);
  found.delete(metadata.resolve.root);
  return [...found].map((id) => {
    const p = packages.get(id);
    return {
      name: p.name,
      version: p.version,
      license: p.license ?? "see below",
      authors: p.authors,
      repository: p.repository,
      folder: dirname(p.manifest_path),
      nested: p.name.endsWith("-sys"),
    };
  });
};

/** The libraries of the windows. */
const modules = (): Part[] => {
  const read = (folder: string) =>
    JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
  const found = new Map<string, Part>();
  const visit = (name: string) => {
    const folder = join(ROOT, "node_modules", name);
    if (found.has(name) || !existsSync(folder)) return;
    const p = read(folder);
    found.set(name, {
      name,
      version: p.version,
      license: p.license ?? "see below",
      authors: [p.author?.name ?? p.author].filter(Boolean),
      repository: p.repository?.url ?? p.repository ?? null,
      folder,
      nested: false,
    });
    Object.keys(p.dependencies ?? {}).forEach(visit);
  };
  // Tailwind's plugin only runs in the build.
  Object.keys(read(ROOT).dependencies)
    .filter((name) => name !== "@tailwindcss/vite")
    .forEach(visit);
  return [...found.values()];
};

const tidy = (text: string) =>
  text
    .replace(/\r\n?/g, "\n")
    .replace(/[ \t]+$/gm, "")
    .trim();

const mit = (holder: string) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;

const byName = (a: Part, b: Part) =>
  `${a.name} ${a.version}` < `${b.name} ${b.version}` ? -1 : 1;
const parts = [...crates().sort(byName), ...modules().sort(byName)];
const own = new Map(parts.map((p) => [p, licenseFiles(p.folder, p.nested)]));

const isMit = (file: string) => /mit/i.test(file.split("/").pop() ?? "");

/** Its own texts. Where one may choose, the MIT one is enough. */
const textsOf = (part: Part): string[] => {
  const files = own.get(part) ?? [];
  const chosen =
    / or |\//i.test(part.license) && !part.nested && files.some(isMit)
      ? files.filter(isMit)
      : files;
  if (chosen.length)
    return chosen.map((file) => tidy(readFileSync(file, "utf8")));
  if (/\bMIT\b/.test(part.license))
    return [mit(part.authors.join(", ") || `the authors of ${part.name}`)];
  // The package came without the text: the same license from another one.
  const source = parts.find(
    (p) => p.license === part.license && own.get(p)?.length,
  );
  if (!source) throw new Error(`No license text for ${part.name}`);
  return own.get(source)!.map((file) => tidy(readFileSync(file, "utf8")));
};

const users = new Map<string, string[]>();
const add = (text: string, user: string) =>
  users.set(text, [...(users.get(text) ?? []), user]);
add(
  tidy(readFileSync(join(ROOT, "LICENSE"), "utf8")),
  "Handy, which Parrot is based on",
);
add(mit("2020-present Silero Team"), "Silero VAD, the voice detection model");
for (const part of parts)
  for (const text of new Set(textsOf(part)))
    add(text, `${part.name} ${part.version} (${part.license})`);

const line = "=".repeat(80);
const result = [
  "Parrot is built with the work of many people. These are their licenses.",
  ...[...users].map(
    ([text, names]) => `${line}\n${names.join("\n")}\n${line}\n\n${text}`,
  ),
]
  .join("\n\n")
  .concat("\n");

if (process.argv.includes("--check")) {
  if (!existsSync(OUT) || readFileSync(OUT, "utf8") !== result) {
    console.error(`${OUT} is out of date. Run: bun run licenses`);
    process.exit(1);
  }
} else {
  writeFileSync(OUT, result);
  console.log(`${parts.length} libraries, ${users.size} texts: ${OUT}`);
}
