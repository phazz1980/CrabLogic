import { describe, expect, it } from "vitest";
import {
  blocksIn,
  currentFolder,
  filterGroups,
  filterUserBlocks,
  itemText,
  leaf,
  parentOf,
  subfolders,
} from "@/logic/libraryTree";

const folders = [{ path: "Набор", version: 2 }, { path: "Набор/Папка" }, { path: "Раздел" }];
const blocks = [
  { type: "my_pid", name: "Мой ПИД", description: "регулятор", group: "Набор" },
  { type: "my_led", name: "Мигалка", description: "светодиод", group: "Набор/Папка" },
  { type: "loose", name: "Без места", description: "", group: "" },
];

describe("libraryTree", () => {
  it("splits folder paths", () => {
    expect(leaf("А/Б/В")).toBe("В");
    expect(parentOf("А/Б/В")).toBe("А/Б");
    expect(parentOf("А")).toBe("");
  });

  it("lists subfolders and blocks of a folder", () => {
    expect(subfolders(folders, "").map((f) => f.path)).toEqual(["Набор", "Раздел"]);
    expect(subfolders(folders, "Набор").map((f) => f.path)).toEqual(["Набор/Папка"]);
    expect(blocksIn(blocks, "Набор/Папка").map((b) => b.type)).toEqual(["my_led"]);
    expect(blocksIn(blocks, "").map((b) => b.type)).toEqual(["loose"]);
  });

  it("writes the symbol after the name as egui does", () => {
    expect(itemText({ type: "timer_on", name: "Задержка", symbol: "TON", description: "" })).toBe(
      "Задержка  (TON)",
    );
    expect(itemText({ type: "and", name: "И", description: "" })).toBe("И");
  });

  it("filters by name, type, symbol and description", () => {
    const groups = [
      {
        group: "Таймеры",
        items: [
          { type: "timer_on", name: "Задержка", symbol: "TON", description: "" },
          { type: "pulse", name: "Импульс", description: "" },
        ],
      },
      { group: "Логика", items: [{ type: "and", name: "И", description: "" }] },
    ];
    expect(filterGroups(groups, "ton")).toEqual([{ group: "Таймеры", items: [groups[0].items[0]] }]);
    expect(filterGroups(groups, "")).toEqual(groups);
    expect(filterUserBlocks(blocks, "светод").map((b) => b.type)).toEqual(["my_led"]);
  });

  it("puts new items into the selected folder or the folder of the selected block", () => {
    expect(currentFolder(null, blocks)).toBe("");
    expect(currentFolder({ kind: "folder", path: "Раздел" }, blocks)).toBe("Раздел");
    expect(currentFolder({ kind: "block", type: "my_led" }, blocks)).toBe("Набор/Папка");
  });
});
