import { useEffect, useState } from "react";
import { Check, Maximize2, Minimize2, Moon, Sun, X } from "lucide-react";
import * as api from "@crab/shared/api";
import {
  EDITOR_LANGUAGES,
  PERIODS_MS,
  type EditorSettings,
  type NewProjectOptions,
  type ProjectSettings,
  type Status,
} from "@crab/shared/api";
import { SEEDS, toHex } from "@crab/shared/theme/material";
import { BoardEditorDialog } from "@/components/BoardEditorDialog";
import { Switch } from "@/components/Switch";
import { TelemetryPreview } from "@/components/TelemetryConsentDialog";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { cn } from "@/lib/utils";
import { LOGIC_ZOOM_OPTIONS, parseLogicZoom, type LogicZoomChoice } from "@/logic/defaultZoom";
import type { ThemeControls } from "@/theme/useTheme";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

const FIELD_CLASS =
  "h-9 w-full rounded-lg border border-input bg-background px-3 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

export type SettingsTab = "editor" | "board" | "project";

export interface SettingsDialogProps {
  theme: ThemeControls;
  logicZoom: LogicZoomChoice;
  onLogicZoomChange: (zoom: LogicZoomChoice) => void;
  hasProject: boolean;
  initialTab?: SettingsTab;
  onClose: () => void;
  onEditorSettingsChanged: (settings: EditorSettings) => void;
  onProjectSaved: (status: Status) => void;
  onNotice: (text: string) => void;
}

/** Editor, board, and project settings dialog (egui settings ported to Tauri). */
export function SettingsDialog({
  theme,
  logicZoom,
  onLogicZoomChange,
  hasProject,
  initialTab = "editor",
  onClose,
  onEditorSettingsChanged,
  onProjectSaved,
  onNotice,
}: SettingsDialogProps) {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [fullscreen, setFullscreen] = useState(false);

  const [editorForm, setEditorForm] = useState<EditorSettings | null>(null);
  const [editorBusy, setEditorBusy] = useState(false);
  const [editorError, setEditorError] = useState<string | null>(null);
  const [assocBusy, setAssocBusy] = useState(false);
  const [statsOn, setStatsOn] = useState(false);
  const [statsPreview, setStatsPreview] = useState(false);

  const [projectForm, setProjectForm] = useState<ProjectSettings | null>(null);
  const [options, setOptions] = useState<NewProjectOptions | null>(null);
  const [projectBusy, setProjectBusy] = useState(false);
  const [projectError, setProjectError] = useState<string | null>(null);
  const [boardEditor, setBoardEditor] = useState<{ id: string | null } | null>(null);

  useEffect(() => {
    void api
      .telemetryConsent()
      .then((c) => setStatsOn(c === "yes"))
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    let alive = true;
    void api.editorSettings().then((s) => {
      if (alive) setEditorForm(s);
    });
    void api.isFullscreen().then((fs) => {
      if (alive) setFullscreen(fs);
    });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (!hasProject) {
      setProjectForm(null);
      return;
    }
    let alive = true;
    Promise.all([api.projectSettings(), api.newProjectOptions()])
      .then(([proj, opts]) => {
        if (!alive) return;
        setProjectForm(proj);
        setOptions(opts);
        setProjectError(null);
      })
      .catch((e: unknown) => {
        if (alive) setProjectError(errorText(e));
      });
    return () => {
      alive = false;
    };
  }, [hasProject]);

  const saveEditor = async (next: EditorSettings) => {
    setEditorBusy(true);
    setEditorError(null);
    try {
      const saved = await api.saveEditorSettings(next);
      setEditorForm(saved);
      onEditorSettingsChanged(saved);
    } catch (e) {
      setEditorError(errorText(e));
    } finally {
      setEditorBusy(false);
    }
  };

  const registerAssoc = async () => {
    setAssocBusy(true);
    setEditorError(null);
    try {
      await api.registerFileAssoc();
      const status = await api.projectFileAssociation();
      if (status === "current") onNotice("Файлы .crab открываются этим редактором");
      else setEditorError("Редактор зарегистрирован. Чтобы сделать его программой по умолчанию, выбери его в Windows: Открыть с помощью → Выбрать другое приложение → Всегда.");
    } catch (e) {
      setEditorError(errorText(e));
    } finally {
      setAssocBusy(false);
    }
  };

  const toggleFs = async () => {
    try {
      const next = await api.toggleFullscreen();
      setFullscreen(next);
    } catch (e) {
      setEditorError(errorText(e));
    }
  };

  /** Saves the project settings, then writes the network key to the board on the selected COM port. */
  const writeKey = async () => {
    if (!projectForm) return;
    setProjectBusy(true);
    setProjectError(null);
    try {
      onProjectSaved(await api.saveProjectSettings(projectForm));
      const port = projectForm.port && /^COM\d+$/i.test(projectForm.port) ? projectForm.port : null;
      onNotice(await api.writeNetKey(port));
    } catch (e) {
      setProjectError(errorText(e));
    } finally {
      setProjectBusy(false);
    }
  };

  const saveProject = async () => {
    if (!projectForm) return;
    setProjectBusy(true);
    setProjectError(null);
    try {
      const nextStatus = await api.saveProjectSettings(projectForm);
      onProjectSaved(nextStatus);
      onNotice("Настройки проекта применены");
      onClose();
    } catch (e) {
      setProjectError(errorText(e));
    } finally {
      setProjectBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-dialog-title"
        className="flex max-h-[90vh] w-full max-w-xl flex-col"
      >
        <CardHeader className="flex flex-row items-center justify-between space-y-0 pb-3">
          <CardTitle id="settings-dialog-title" className="text-base">
            {initialTab === "editor" ? "Настройки" : "Настройки МК"}
          </CardTitle>
          <Button type="button" variant="ghost" size="icon" aria-label="Закрыть" onClick={onClose}>
            <X className="size-4" />
          </Button>
        </CardHeader>

        <CardContent className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
          <Tabs value={tab} onValueChange={(v) => setTab(v as SettingsTab)}>
            {/* Editor settings stand alone; board and project open from the controller button. */}
            {initialTab !== "editor" && (
              <TabsList className="w-fit">
                <TabsTrigger value="board">Плата</TabsTrigger>
                <TabsTrigger value="project">Проект</TabsTrigger>
              </TabsList>
            )}

            <TabsContent value="editor" className="mt-4 flex flex-col gap-4">
              {/* Оформление */}
              <div className="flex flex-col gap-2">
                <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">Оформление</div>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <button
                    type="button"
                    title="Переключить светлое и тёмное оформление интерфейса и листов"
                    onClick={theme.toggleDark}
                    className="flex flex-1 items-center justify-between rounded-lg border border-input px-3 py-2 text-sm hover:bg-accent"
                  >
                    <span className="flex items-center gap-2">
                      {theme.dark ? <Moon className="size-4" /> : <Sun className="size-4" />}
                      Тёмная тема
                    </span>
                    <span
                      aria-hidden="true"
                      className={cn(
                        "relative inline-flex h-5 w-9 items-center rounded-full transition-colors",
                        theme.dark ? "bg-primary" : "bg-muted-foreground/40",
                      )}
                    >
                      <span
                        className={cn(
                          "absolute size-4 rounded-full bg-white shadow transition-transform",
                          theme.dark ? "translate-x-4" : "translate-x-0.5",
                        )}
                      />
                    </span>
                  </button>

                  <Button
                    type="button"
                    variant="outline"
                    title="Развернуть окно редактора на весь экран (F11)"
                    onClick={() => void toggleFs()}
                    className="gap-2"
                  >
                    {fullscreen ? <Minimize2 className="size-4" /> : <Maximize2 className="size-4" />}
                    {fullscreen ? "Обычный режим (F11)" : "На весь экран (F11)"}
                  </Button>
                </div>

                <div className="mt-1 flex flex-wrap gap-2">
                  {SEEDS.map((seed, index) => {
                    const selected = index === theme.seed;
                    return (
                      <button
                        key={seed.name}
                        type="button"
                        title={seed.name}
                        aria-label={seed.name}
                        aria-pressed={selected}
                        onClick={() => theme.setSeed(index)}
                        style={{ backgroundColor: toHex(seed.color) }}
                        className={cn(
                          "flex size-7 items-center justify-center rounded-full outline-none transition-transform hover:scale-110 focus-visible:ring-2 focus-visible:ring-ring",
                          selected && "ring-2 ring-foreground ring-offset-2 ring-offset-popover",
                        )}
                      >
                        {selected && <Check className="size-4 text-white" />}
                      </button>
                    );
                  })}
                </div>

                <label
                  className="mt-1 flex flex-col gap-1 text-sm"
                  title="Масштаб холста схемы при запуске, переключении листа и по кнопке Fit View"
                >
                  <span className="text-muted-foreground">Масштаб поля логики по умолчанию</span>
                  <select
                    value={String(logicZoom)}
                    onChange={(e) => onLogicZoomChange(parseLogicZoom(e.target.value))}
                    className={FIELD_CLASS}
                  >
                    {LOGIC_ZOOM_OPTIONS.map((opt) => (
                      <option key={String(opt.value)} value={String(opt.value)}>
                        {opt.label}
                      </option>
                    ))}
                  </select>
                </label>
              </div>

              <Separator />

              {editorForm && (
                <>
                  {/* Автосохранение */}
                  <div className="flex flex-col gap-2">
                    <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                      Автосохранение
                    </div>
                    <label
                      className="flex items-center gap-2 text-sm"
                      title="Как часто автоматически сохранять открытый проект с несохранёнными изменениями; 0 — выключено"
                    >
                      <span className="text-muted-foreground">Период (0–240 мин):</span>
                      <input
                        type="number"
                        min={0}
                        max={240}
                        value={editorForm.autosave_minutes}
                        onChange={(e) => {
                          const v = Math.max(0, Math.min(240, Number(e.target.value) || 0));
                          setEditorForm({ ...editorForm, autosave_minutes: v });
                        }}
                        onBlur={() => void saveEditor(editorForm)}
                        className="h-8 w-24 rounded-lg border border-input bg-background px-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
                      />
                    </label>
                  </div>

                  <Separator />

                  {/* Язык интерфейса */}
                  <label
                    className="flex flex-col gap-1 text-sm"
                    title="Язык интерфейса (сохраняется в общем файле настроек редактора)"
                  >
                    <span className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                      Language / Язык
                    </span>
                    <select
                      value={editorForm.language}
                      onChange={(e) => {
                        const next = { ...editorForm, language: e.target.value };
                        setEditorForm(next);
                        void saveEditor(next);
                      }}
                      className={FIELD_CLASS}
                    >
                      {EDITOR_LANGUAGES.map((lang) => (
                        <option key={lang.code} value={lang.code}>
                          {lang.nativeName}
                        </option>
                      ))}
                    </select>
                  </label>

                  <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <Button
                      type="button"
                      variant="outline"
                      title="Связать файлы проектов (.crab), наборов блоков (.crabblocks) и плат (.crabboard) с этим редактором в Проводнике Windows"
                      disabled={assocBusy}
                      onClick={() => void registerAssoc()}
                    >
                      Открывать .crab двойным щелчком
                    </Button>
                    <Button type="button" disabled={editorBusy} onClick={() => void saveEditor(editorForm)}>
                      Сохранить
                    </Button>
                  </div>
                </>
              )}

              <Separator />

              {/* Статистика */}
              <div className="flex flex-col gap-2">
                <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">Статистика</div>
                <div className="flex items-center justify-between gap-2 text-sm">
                  <span>Отправлять анонимную статистику</span>
                  <Switch
                    label="Отправлять анонимную статистику"
                    checked={statsOn}
                    onChange={(on) => {
                      setStatsOn(on);
                      void api.telemetrySetConsent(on).catch((e: unknown) => setEditorError(errorText(e)));
                    }}
                  />
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="w-fit"
                  onClick={() => setStatsPreview((p) => !p)}
                >
                  Показать, что отправляется
                </Button>
                {statsPreview && <TelemetryPreview />}
              </div>

              {editorError && <p className="text-sm text-destructive">{editorError}</p>}
            </TabsContent>

            <TabsContent value="board" className="mt-4 flex flex-col gap-4">
              {!hasProject ? (
                <p className="text-sm text-muted-foreground">
                  Откройте или создайте проект, чтобы изменить настройки платы.
                </p>
              ) : projectForm ? (
                <>
                  {/* Настройки МК */}
                  <div className="flex flex-col gap-2.5">
                    {options && (
                      <div className="flex flex-col gap-1 text-sm">
                        <span className="text-muted-foreground">Плата</span>
                        <div className="flex flex-wrap items-center gap-2">
                          <select
                            title="Целевая плата или контроллер проекта: определяет доступные выводы и прошивку мастера"
                            value={
                              projectForm.model && options.boards.some((b) => b.id === projectForm.model)
                                ? `model:${projectForm.model}`
                                : `fqbn:${projectForm.fqbn}`
                            }
                            onChange={(e) => {
                              const val = e.target.value;
                              if (val.startsWith("model:")) {
                                const modelId = val.slice("model:".length);
                                const board = options.boards.find((b) => b.id === modelId);
                                if (board) {
                                  setProjectForm({ ...projectForm, model: board.id, fqbn: board.fqbn });
                                }
                              } else if (val.startsWith("fqbn:")) {
                                setProjectForm({
                                  ...projectForm,
                                  model: null,
                                  fqbn: val.slice("fqbn:".length),
                                });
                              }
                            }}
                            className={cn(FIELD_CLASS, "min-w-0 flex-1")}
                          >
                            {options.controllers.map((c) => (
                              <option key={`fqbn:${c.fqbn}`} value={`fqbn:${c.fqbn}`}>
                                {c.name}
                              </option>
                            ))}
                            {options.boards.map((b) => (
                              <option key={`model:${b.id}`} value={`model:${b.id}`}>
                                {b.name}
                              </option>
                            ))}
                            {!projectForm.model &&
                              !options.controllers.some((c) => c.fqbn === projectForm.fqbn) && (
                                <option value={`fqbn:${projectForm.fqbn}`}>{projectForm.fqbn}</option>
                              )}
                          </select>
                          {options.boards.find((b) => b.id === projectForm.model)?.user && (
                            <Button
                              type="button"
                              size="sm"
                              variant="outline"
                              title="Открыть редактор выводов выбранной пользовательской платы"
                              onClick={() => setBoardEditor({ id: projectForm.model })}
                            >
                              Изменить плату…
                            </Button>
                          )}
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            title="Создать свою плату с собственной распиновкой"
                            onClick={() => setBoardEditor({ id: null })}
                          >
                            Новая плата…
                          </Button>
                        </div>
                      </div>
                    )}

                  </div>

                  {projectError && <p className="text-sm text-destructive">{projectError}</p>}

                  <div className="flex justify-end gap-2 pt-1">
                    <Button type="button" variant="outline" onClick={onClose}>
                      Отмена
                    </Button>
                    <Button type="button" disabled={projectBusy} onClick={() => void saveProject()}>
                      Сохранить
                    </Button>
                  </div>
                </>
              ) : (
                <p className="text-sm text-muted-foreground">Загрузка настроек платы…</p>
              )}
            </TabsContent>

            <TabsContent value="project" className="mt-4 flex flex-col gap-4">
              {!hasProject ? (
                <p className="text-sm text-muted-foreground">
                  Откройте или создайте проект, чтобы изменить его настройки.
                </p>
              ) : projectForm ? (
                <>
                  {/* Пароль проекта */}
                  <label
                    className="flex flex-col gap-1 text-sm"
                    title="Пароль для генерации сетевого ключа заливки и отладки по сети; сам файл .crab не шифруется"
                  >
                    <span className="text-muted-foreground">Пароль проекта (для заливки и отладки по сети)</span>
                    <input
                      type="password"
                      value={projectForm.password}
                      onChange={(e) => setProjectForm({ ...projectForm, password: e.target.value })}
                      className={FIELD_CLASS}
                    />
                  </label>

                  {/* Сеть без пароля */}
                  <div className="flex flex-col gap-1.5">
                    <div className="flex items-center justify-between gap-2 text-sm">
                      <span title="Плата принимает сетевой вход без пароля (только если пароль не задан)">
                        Разрешить сеть без пароля
                      </span>
                      <Switch
                        label="Разрешить сеть без пароля"
                        checked={projectForm.open_network}
                        onChange={(on) => setProjectForm({ ...projectForm, open_network: on })}
                      />
                    </div>
                    {projectForm.open_network && (
                      <p className="text-xs text-(--md-warning)">
                        Небезопасно: любой в сети сможет управлять платой
                      </p>
                    )}
                  </div>

                  <div className="flex flex-col gap-1.5">
                    <div className="flex items-center justify-between gap-2 text-sm">
                      <span title="Разрешить защищённое удалённое обновление ядра через MQTT">
                        Обновление ядра через MQTT
                      </span>
                      <Switch
                        label="Обновление ядра через MQTT"
                        checked={projectForm.mqtt_ota_enabled}
                        onChange={(on) => setProjectForm({ ...projectForm, mqtt_ota_enabled: on })}
                      />
                    </div>
                    <p className="text-xs text-muted-foreground">
                      Используются настройки MQTT контроллера. {projectForm.mqtt_service_enabled
                        ? "Требуется ядро с поддержкой защищённого MQTT OTA."
                        : "MQTT контроллера выключен — обновление неактивно."}
                    </p>
                  </div>

                  {/* Ключ по USB */}
                  <div className="flex flex-col gap-1.5">
                    <Button
                      type="button"
                      variant="outline"
                      className="w-fit"
                      title="Сохранить настройки и записать сетевой ключ проекта в плату по USB"
                      disabled={projectBusy}
                      onClick={() => void writeKey()}
                    >
                      Записать ключ по USB
                    </Button>
                  </div>

                  {/* Сохранение во флеш */}
                  <div className="flex flex-col gap-2">
                    <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                      Сохранение во флеш
                    </div>
                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                      <label
                        className="flex flex-col gap-1 text-sm"
                        title="Значение пишется во флеш, только если не менялось столько секунд подряд"
                      >
                        <span className="text-muted-foreground">Задержка после изменения, с</span>
                        <input
                          type="number"
                          min={0}
                          max={86400}
                          value={projectForm.retain_settle_s}
                          onChange={(e) =>
                            setProjectForm({
                              ...projectForm,
                              retain_settle_s: Math.max(0, Math.min(86400, Number(e.target.value) || 0)),
                            })
                          }
                          className={FIELD_CLASS}
                        />
                      </label>
                      <label
                        className="flex flex-col gap-1 text-sm"
                        title="Минимум секунд между двумя записями одной переменной; 0 — без ограничения"
                      >
                        <span className="text-muted-foreground">Не чаще раза в, с (0 — без огр.)</span>
                        <input
                          type="number"
                          min={0}
                          max={86400}
                          value={projectForm.retain_period_s}
                          onChange={(e) =>
                            setProjectForm({
                              ...projectForm,
                              retain_period_s: Math.max(0, Math.min(86400, Number(e.target.value) || 0)),
                            })
                          }
                          className={FIELD_CLASS}
                        />
                      </label>
                    </div>
                  </div>

                  {/* Период цикла */}
                  <div
                    className="flex flex-col gap-1.5"
                    title="Как часто контроллер выполняет листы схемы; 1–2 мс — для быстрых процессов, 10 мс — по умолчанию"
                  >
                    <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
                      Период цикла
                    </div>
                    <div className="flex flex-wrap gap-2">
                      {PERIODS_MS.map((ms) => (
                        <Button
                          key={ms}
                          type="button"
                          size="sm"
                          variant={projectForm.period_ms === ms ? "default" : "outline"}
                          onClick={() => setProjectForm({ ...projectForm, period_ms: ms })}
                        >
                          {ms} мс
                        </Button>
                      ))}
                    </div>
                  </div>

                  {projectError && <p className="text-sm text-destructive">{projectError}</p>}

                  <div className="flex justify-end gap-2 pt-1">
                    <Button type="button" variant="outline" onClick={onClose}>
                      Отмена
                    </Button>
                    <Button type="button" disabled={projectBusy} onClick={() => void saveProject()}>
                      Сохранить
                    </Button>
                  </div>
                </>
              ) : (
                <p className="text-sm text-muted-foreground">Загрузка настроек проекта…</p>
              )}
            </TabsContent>
          </Tabs>
        </CardContent>
      </Card>

      {boardEditor && (
        <BoardEditorDialog
          boardId={boardEditor.id}
          onClose={() => setBoardEditor(null)}
          onSaved={(savedId) => {
            void api.newProjectOptions().then((opts) => {
              setOptions(opts);
              const savedBoard = opts.boards.find((b) => b.id === savedId);
              if (projectForm && savedBoard) {
                setProjectForm({ ...projectForm, model: savedBoard.id, fqbn: savedBoard.fqbn });
              }
            });
            onNotice(`Плата «${savedId}» сохранена`);
          }}
          onDeleted={(deletedId) => {
            void api.newProjectOptions().then((opts) => {
              setOptions(opts);
              if (projectForm && projectForm.model === deletedId) {
                setProjectForm({ ...projectForm, model: null });
              }
            });
            onNotice(`Плата «${deletedId}» удалена`);
          }}
        />
      )}
    </div>
  );
}
