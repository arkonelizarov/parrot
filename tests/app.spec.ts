import { test, expect, type Page } from "@playwright/test";

const ENTRY = {
  id: 1,
  file_name: "handy-1.wav",
  timestamp: 1_700_000_000,
  saved: false,
  title: "",
  transcription_text: "Move the review to Thursday",
  post_processed_text: null,
  post_process_prompt: null,
  post_process_requested: false,
};

const SETTINGS = {
  onboarding_completed: true,
  bindings: {
    transcribe: { id: "transcribe", current_binding: "option+space" },
  },
  history_limit: 1000,
  recording_retention_period: "preserve_limit",
  keep_recordings: true,
  auto_update: true,
  autostart_enabled: false,
  post_process_enabled: false,
};

/** Opens the window with `answers` in place of the Rust side. */
const open = async (page: Page, answers: Record<string, unknown> = {}) => {
  await page.addInitScript(
    (answers) => {
      let id = 1;
      const calls: string[] = [];
      Object.assign(window, {
        calls,
        __TAURI_OS_PLUGIN_INTERNALS__: {
          platform: "macos",
          os_type: "macos",
          family: "unix",
          arch: "aarch64",
          version: "26.0",
          eol: "\n",
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
        __TAURI_INTERNALS__: {
          metadata: {
            currentWindow: { label: "main" },
            currentWebview: { windowLabel: "main", label: "main" },
          },
          transformCallback: () => id++,
          unregisterCallback() {},
          convertFileSrc: (path: string) => path,
          invoke: async (command: string) => {
            calls.push(command);
            if (command.startsWith("plugin:macos-permissions"))
              return answers.permissions;
            if (command === "app_version") return "1.0.0 (21)";
            if (command === "plugin:event|listen") return id++;
            const answer = answers[command] as { refused?: string } | undefined;
            if (answer?.refused) throw answer.refused;
            return answer ?? null;
          },
        },
      });
    },
    {
      get_app_settings: SETTINGS,
      get_default_settings: SETTINGS,
      get_history_entries: { entries: [ENTRY], has_more: false },
      get_history_stats: { count: 1, bytes: 1000, has_damaged_copy: false },
      get_available_models: [],
      get_available_microphones: [],
      get_active_notices: [],
      get_update_status: { version: null, stage: "idle" },
      permissions: true,
      is_just_renamed: false,
      runs_from_a_disk_image: false,
      finish_rename: { auto_launch: false, ai_key: false },
      ...answers,
    },
  );
  await page.goto("/");
};

const calls = (page: Page, command: string) =>
  page.evaluate(
    (command) =>
      (window as unknown as { calls: string[] }).calls.filter(
        (call) => call === command,
      ).length,
    command,
  );

test("shows how to dictate and what was dictated", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("heading", { name: "Dictate" })).toBeVisible();
  await page.getByText("History", { exact: true }).click();
  await expect(page.getByText(ENTRY.transcription_text)).toBeVisible();
});

test("asks before a dictation is deleted", async ({ page }) => {
  await open(page);
  await page.getByText("History", { exact: true }).click();
  const copy = page.getByRole("button", { name: "Copy", exact: true });
  const question = page.getByRole("alertdialog");

  await copy.press("Backspace");
  await question.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await question.getByRole("button", { name: "Cancel" }).click();
  await expect(question).toBeHidden();
  expect(await calls(page, "delete_history_entry")).toBe(0);

  await copy.press("Backspace");
  await question.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await question.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText(ENTRY.transcription_text)).toBeHidden();
  expect(await calls(page, "delete_history_entry")).toBe(1);
});

test("names the version as Apple does, with the build", async ({ page }) => {
  await open(page);
  await expect(
    page.getByText(/^Auto-update (on|off), 1\.0\.0 \(21\)$/),
  ).toBeAttached();
});

test("a refused setting goes back and says so", async ({ page }) => {
  await open(page, {
    change_keep_recordings_setting: { refused: "The disk is full" },
  });
  await page.getByText("History", { exact: true }).click();
  const recordings = page.getByRole("checkbox", { name: "Voice recordings" });
  await recordings.press("Space");
  await expect(
    page.getByRole("status").filter({ hasText: "The disk is full" }),
  ).toBeVisible();
  await expect(recordings).toBeChecked();
});

test("says that macOS has to allow Auto-launch", async ({ page }) => {
  await open(page, {
    change_autostart_setting: { refused: "needs-approval" },
  });
  const launch = page.getByRole("button", { name: "Auto-launch" });
  await launch.click();
  await expect(
    page
      .getByRole("status")
      .filter({ hasText: "System Settings → General → Login Items." }),
  ).toBeVisible();
  await expect(launch).toHaveAttribute("aria-pressed", "false");
});

test("an unused key can be removed", async ({ page }) => {
  await open(page, { has_unused_ai_key: true });
  await page.getByRole("button", { name: "Remove key" }).click();
  expect(await calls(page, "set_ai_key")).toBe(1);
});

const MOVE = "Move Parrot to Applications.";
const PLACE_NOTICE = {
  code: "MoveToApplications",
  source: "place",
  level: "warning",
  detail: null,
};

test("asks to be moved off the disk image when the window opens", async ({
  page,
}) => {
  await open(page, {
    runs_from_a_disk_image: true,
    get_active_notices: [PLACE_NOTICE],
  });
  await expect(
    page.getByRole("status").filter({ hasText: MOVE }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Auto-launch" })).toBeVisible();
});

test("asks for no permission on the disk image", async ({ page }) => {
  await open(page, { permissions: false, runs_from_a_disk_image: true });
  await expect(page.getByRole("heading", { name: MOVE })).toBeVisible();
  await expect(page.getByRole("button", { name: "Continue" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Start" })).toBeDisabled();
});

test("asks for permissions in Applications", async ({ page }) => {
  await open(page, { permissions: false });
  await expect(page.getByRole("button", { name: "Continue" })).toHaveCount(2);
  await expect(page.getByText(MOVE)).toHaveCount(0);
});

test("every button is large enough to hit", async ({ page }) => {
  const bindings = Object.fromEntries(
    ["transcribe", "transcribe_with_post_process", "cancel"].map((id) => [
      id,
      { id, current_binding: "option+space" },
    ]),
  );
  await open(page, {
    get_app_settings: { ...SETTINGS, post_process_enabled: true, bindings },
    get_active_notices: [PLACE_NOTICE],
    get_update_status: { version: "1.0.1", stage: "idle" },
    get_history_entries: {
      entries: [{ ...ENTRY, transcription_text: "A long one. ".repeat(300) }],
      has_more: false,
    },
  });
  const small = () =>
    page.locator("button:visible").evaluateAll((buttons) =>
      buttons
        .map((button) => ({
          name: button.getAttribute("aria-label") ?? button.textContent,
          size: button.getBoundingClientRect(),
        }))
        .filter(({ size }) => size.width < 20 || size.height < 20)
        .map(({ name, size }) => `${name}: ${size.width}x${size.height}`),
    );
  await expect(page.getByRole("button", { name: "Auto-launch" })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Edit prompt" }).first(),
  ).toBeVisible();
  expect(await small()).toEqual([]);
  await page.getByText("History", { exact: true }).click();
  await expect(page.getByRole("button", { name: "Show more" })).toBeVisible();
  expect(await small()).toEqual([]);
});
