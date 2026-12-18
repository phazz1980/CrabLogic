// Pure helpers of the «Новый проект» dialog: the form state, its validation and the create arguments.

import type { CreateProjectArgs, ExampleOption, NewProjectOptions } from "./api";

export function groupExamples(examples: readonly ExampleOption[]): { title: string; items: ExampleOption[] }[] {
  const groups = new Map<string, ExampleOption[]>();
  for (const example of examples) {
    const title = example.category || "Другие примеры";
    const items = groups.get(title);
    if (items) items.push(example);
    else groups.set(title, [example]);
  }
  return [...groups].map(([title, items]) => ({ title, items }));
}

export type StartMode = "empty" | "example";
export type LinkMode = "usb" | "network";

export interface NewProjectForm {
  name: string;
  /** The controller fqbn picked on the cards or in «Другие». Ignored while a board is chosen. */
  controller: string;
  /** Id of a ready-made board, or "" for none. */
  board: string;
  start: StartMode;
  example: string;
  description: string;
  link: LinkMode;
  host: string;
  password: string;
  folder: string;
}

/** The form before the user touches anything: ESP32, empty project, USB, the default folder. */
export function initialForm(options: NewProjectOptions): NewProjectForm {
  const esp32 =
    options.controllers.find((c) => c.main && c.name === "ESP32") ??
    options.controllers.find((c) => c.main) ??
    options.controllers[0];
  return {
    name: "",
    controller: esp32?.fqbn ?? "",
    board: "",
    start: "empty",
    example: options.examples[0]?.id ?? "",
    description: "",
    link: "usb",
    host: "",
    password: "",
    folder: options.folder,
  };
}

/** The controller the project will use: the chosen board's, else the picked controller. */
export function effectiveFqbn(form: NewProjectForm, options: NewProjectOptions): string {
  if (form.board) {
    const board = options.boards.find((b) => b.id === form.board);
    if (board) return board.fqbn;
  }
  return form.controller;
}

/** The name the project gets: the typed one, or the default. */
export function effectiveName(form: NewProjectForm, options: NewProjectOptions): string {
  return form.name.trim() || options.default_name;
}

/** Why «Создать» is off, as text for the user; null when the form can be sent. */
export function validateForm(form: NewProjectForm): string | null {
  if (form.folder.trim() === "") return "Укажите папку";
  if (form.start === "example" && form.example === "") return "Выберите пример";
  if (form.link === "network") {
    if (form.host.trim() === "") return "Укажите адрес платы";
    if (form.password === "") return "Для заливки по сети нужен пароль";
  }
  return null;
}

/** Arguments of `create_project` for the form; an empty name is left out so the default applies. */
export function buildCreateArgs(
  form: NewProjectForm,
  options: NewProjectOptions,
  onExists?: "open" | "suggested",
): CreateProjectArgs {
  const args: CreateProjectArgs = { fqbn: effectiveFqbn(form, options) };
  const name = form.name.trim();
  if (name !== "") args.name = name;
  const folder = form.folder.trim();
  if (folder !== "") args.folder = folder;
  if (form.board !== "") args.board = form.board;
  if (form.start === "example") args.example = form.example;
  const description = form.description.trim();
  if (description !== "") args.description = description;
  if (form.link === "network") {
    args.host = form.host.trim();
    args.password = form.password;
  }
  if (onExists) args.on_exists = onExists;
  return args;
}
