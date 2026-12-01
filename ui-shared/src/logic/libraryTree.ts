import type { LibGroup, LibItem, UserBlock, UserFolder } from "../api";

/** Last part of a folder path. */
export function leaf(path: string): string {
  const i = path.lastIndexOf("/");
  return i < 0 ? path : path.slice(i + 1);
}

/** Parent of a folder path; `""` for a top folder. */
export function parentOf(path: string): string {
  const i = path.lastIndexOf("/");
  return i < 0 ? "" : path.slice(0, i);
}

/** Direct subfolders of `path` (`""` — the top: packs and sections). */
export function subfolders(folders: UserFolder[], path: string): UserFolder[] {
  return folders.filter((f) => parentOf(f.path) === path);
}

/** Blocks that lie right in the folder `path`. */
export function blocksIn(blocks: UserBlock[], path: string): UserBlock[] {
  return blocks.filter((b) => b.group === path);
}

/** Text of a built-in row as in egui: `Имя  (символ)`. */
export function itemText(item: LibItem): string {
  return item.symbol ? `${item.name}  (${item.symbol})` : item.name;
}

function hit(query: string, ...fields: string[]): boolean {
  const q = query.trim().toLowerCase();
  return q === "" || fields.some((f) => f.toLowerCase().includes(q));
}

/** Built-in groups with only the matching items; groups without matches drop out. */
export function filterGroups(groups: LibGroup[], query: string): LibGroup[] {
  return groups
    .map((g) => ({
      group: g.group,
      items: g.items.filter((i) => hit(query, i.type, i.name, i.symbol ?? "", i.description)),
    }))
    .filter((g) => g.items.length > 0);
}

/** User blocks matching the search, with their place shown in the search list. */
export function filterUserBlocks(blocks: UserBlock[], query: string): UserBlock[] {
  return blocks.filter((b) => hit(query, b.type, b.name, b.description));
}

/** The folder a new item goes into: the selected folder, or the folder of the selected block. */
export function currentFolder(
  selected: { kind: "folder"; path: string } | { kind: "block"; type: string } | null,
  blocks: UserBlock[],
): string {
  if (!selected) return "";
  if (selected.kind === "folder") return selected.path;
  return blocks.find((b) => b.type === selected.type)?.group ?? "";
}
