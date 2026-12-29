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
      const sent: Record<string, unknown> = {};
      const callbacks = new Map<number, unknown>();
      type Listener = (event: unknown) => void;
      const listeners: [string, Listener][] = [];
      Object.assign(window, {
        calls,
        sent,
        callbacks,
        answers,
        /** What Rust does with `app.emit`. */
        emit: (event: string, payload: unknown) =>
          listeners
            .filter(([name]) => name === event)
            .forEach(([, listener]) => listener({ event, id: 0, payload })),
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
          transformCallback: (callback: unknown) => {
            callbacks.set(id, callback);
            return id++;
          },
          unregisterCallback() {},
          convertFileSrc: (path: string) => path,
          invoke: async (command: string, args?: unknown) => {
            calls.push(command);
            sent[command] = args;
            if (command.startsWith("plugin:macos-permissions"))
              return answers.permissions;
            if (command === "app_version") return "1.0.0 (21)";
            if (command === "plugin:event|listen") {
              const { event, handler } = args as {
                event: string;
                handler: number;
              };
              listeners.push([event, callbacks.get(handler) as Listener]);
              return id++;
            }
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
      count_popular_names: 0,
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

test("turns Claude access on and says how to connect Claude", async ({
  page,
}) => {
  await open(page);
  const access = page.getByRole("button", { name: "Claude access" });
  const next = page.getByText("Now connect Claude.");
  await expect(access).toHaveAttribute("aria-pressed", "false");
  await expect(access).toHaveAccessibleDescription(/go to its AI service/);
  await expect(next).toBeHidden();
  /** What Rust saves. */
  const save = (on: boolean, connect: boolean) =>
    page.evaluate(
      ([on, connect]) => {
        const { answers } = window as unknown as {
          answers: { get_app_settings: Record<string, unknown> };
        };
        answers.get_app_settings = {
          ...answers.get_app_settings,
          claude_access: on,
          claude_to_connect: connect,
        };
      },
      [on, connect],
    );

  await save(true, true);
  await access.click();
  await expect(access).toHaveAttribute("aria-pressed", "true");
  await expect(next).toBeVisible();
  // The tip would cover it, so it's gone until the pointer comes back.
  const tip = access.locator("span");
  await expect(tip).toBeHidden();
  await page.mouse.move(5, 300);
  await access.hover();
  await expect(tip).toBeVisible();

  await save(true, false);
  await page.getByRole("button", { name: "Show How" }).click();
  await expect(next).toBeHidden();
  await expect(access).toHaveAttribute("aria-pressed", "true");
  expect(await calls(page, "show_how_to_connect_claude")).toBe(1);

  await save(false, false);
  await access.click();
  await expect(access).toHaveAttribute("aria-pressed", "false");
});

test("shows at once what is changed under the menu bar icon", async ({
  page,
}) => {
  await open(page);
  const access = page.getByRole("button", { name: "Claude access" });
  const next = page.getByText("Now connect Claude.");
  await expect(access).toHaveAttribute("aria-pressed", "false");
  /** What Rust does for a click in the other window. */
  const change = (on: boolean, connect: boolean) =>
    page.evaluate(
      ([on, connect]) => {
        const { answers, emit } = window as unknown as {
          answers: { get_app_settings: Record<string, unknown> };
          emit: (event: string, payload: unknown) => void;
        };
        answers.get_app_settings = {
          ...answers.get_app_settings,
          claude_access: on,
          claude_to_connect: connect,
        };
        emit("settings-changed", { setting: "claude_access" });
      },
      [on, connect],
    );

  await change(true, true);
  await expect(access).toHaveAttribute("aria-pressed", "true");
  await expect(next).toBeVisible();
  await change(true, false);
  await expect(next).toBeHidden();
  await expect(access).toHaveAttribute("aria-pressed", "true");
  await change(false, false);
  await expect(access).toHaveAttribute("aria-pressed", "false");
  expect(await calls(page, "change_claude_access_setting")).toBe(0);
});

test("how to connect Claude is there again when the window opens", async ({
  page,
}) => {
  await open(page, {
    get_app_settings: {
      ...SETTINGS,
      claude_access: true,
      claude_to_connect: true,
    },
    show_how_to_connect_claude: { refused: "No browser" },
  });
  const next = page.getByText("Now connect Claude.");
  await expect(next).toBeVisible();
  // It stays if the help can't be opened.
  await page.getByRole("button", { name: "Show How" }).click();
  await expect(page.getByText("No browser").first()).toBeVisible();
  await expect(next).toBeVisible();
});

test("Claude access that can't be saved stays off", async ({ page }) => {
  await open(page, {
    change_claude_access_setting: { refused: "The disk is full" },
  });
  const access = page.getByRole("button", { name: "Claude access" });
  await access.click();
  await expect(page.getByText("The disk is full").first()).toBeVisible();
  await expect(access).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByText("Now connect Claude")).toBeHidden();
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

/** What `command` was last called with. */
const sent = (page: Page, command: string) =>
  page.evaluate(
    (command) =>
      (window as unknown as { sent: Record<string, unknown> }).sent[command],
    command,
  );

const DICTIONARY = [{ word: "Voyk", heard: ["воин"] }];

/** Changes what `command` answers from now on. */
const answer = (page: Page, command: string, answer: unknown) =>
  page.evaluate(
    ([command, answer]) => {
      const { answers } = window as unknown as {
        answers: Record<string, unknown>;
      };
      answers[command as string] = answer;
    },
    [command, answer],
  );

test("downloads the popular names only when asked, and removes them", async ({
  page,
}) => {
  await open(page, {
    get_dictionary: DICTIONARY,
    download_popular_names: { refused: "offline" },
  });
  await page.getByText("Dictionary", { exact: true }).click();
  const download = page.getByRole("button", { name: "Download", exact: true });
  await expect(download).toBeVisible();
  expect(await calls(page, "download_popular_names")).toBe(0);

  await download.click();
  await expect(page.getByText(/^Couldn't download the list/)).toBeVisible();
  await answer(page, "download_popular_names", { refused: "wrong" });
  await download.click();
  await expect(page.getByText(/^The list on GitHub is damaged/)).toBeVisible();

  await answer(page, "download_popular_names", 176);
  await download.click();
  await expect(page.getByText(/^176 names spelled right/)).toBeVisible();
  await expect(download).toBeHidden();
  // The user's own words are still there, and only they are in the list below.
  await expect(page.getByRole("listitem")).toHaveCount(1);

  await page.getByRole("button", { name: "Remove popular names" }).click();
  await expect(download).toBeVisible();
  expect(await calls(page, "remove_popular_names")).toBe(1);
});

test("adds a word to the dictionary", async ({ page }) => {
  const added = [{ word: "Orvaigen", heard: [] }, ...DICTIONARY];
  await open(page, { get_dictionary: DICTIONARY, add_word: added });
  await page.getByText("Dictionary", { exact: true }).click();
  await expect(page.getByText("Also heard as воин")).toBeVisible();
  await answer(page, "get_dictionary", added);
  const word = page.getByRole("textbox", { name: "Add a name or a word" });
  await word.fill("Orvaigen");
  await word.press("Enter");
  await expect(word).toHaveValue("");
  await expect(page.getByText("Orvaigen", { exact: true })).toBeVisible();
  expect(await sent(page, "add_word")).toEqual({
    entry: { word: "Orvaigen", heard: [] },
  });
});

test("changes and deletes a word", async ({ page }) => {
  const changed = [{ word: "Voyk", heard: ["воин", "вой"] }];
  await open(page, {
    get_dictionary: DICTIONARY,
    change_word: changed,
    remove_word: [],
  });
  await page.getByText("Dictionary", { exact: true }).click();
  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByRole("textbox", { name: "Also heard as" }).fill("воин, вой");
  await answer(page, "get_dictionary", changed);
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Also heard as воин, вой")).toBeVisible();
  // Only the change is made, so what the word was before goes with it.
  expect(await sent(page, "change_word")).toEqual({
    before: DICTIONARY[0],
    after: { word: "Voyk", heard: ["воин", " вой"] },
  });
  await answer(page, "get_dictionary", []);
  await page.getByRole("button", { name: "Delete" }).click();
  await page
    .getByRole("alertdialog")
    .getByRole("button", { name: "Delete" })
    .click();
  await expect(
    page.getByText("Names and words that Parrot keeps getting wrong"),
  ).toBeVisible();
  expect(await sent(page, "remove_word")).toEqual({ word: "Voyk" });
});

test("shows a word added elsewhere, but not under what is typed", async ({
  page,
}) => {
  await open(page, { get_dictionary: DICTIONARY });
  await page.getByText("Dictionary", { exact: true }).click();
  const added = page.getByText("Orvaigen", { exact: true });
  await expect(page.getByText("Voyk", { exact: true })).toBeVisible();
  await answer(page, "get_dictionary", [{ word: "Orvaigen", heard: [] }]);
  await page.getByRole("button", { name: "Edit" }).click();
  const heard = page.getByRole("textbox", { name: "Also heard as" });
  await heard.fill("вой");
  await page.waitForTimeout(2500);
  await expect(heard).toHaveValue("вой");
  await expect(added).toBeHidden();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(added).toBeVisible();
  await expect(page.getByText("Voyk", { exact: true })).toBeHidden();
});

test("a word that can't be saved stays to be corrected", async ({ page }) => {
  await open(page, { add_word: { refused: "too-long" } });
  await page.getByText("Dictionary", { exact: true }).click();
  const word = page.getByRole("textbox", { name: "Add a name or a word" });
  await word.fill("Voyk");
  await word.press("Enter");
  await expect(page.getByText("That's too long for a word.")).toBeVisible();
  await expect(word).toHaveValue("Voyk");
});

/** Clicks an item of the native menu, which the page only describes. */
const pickFromMenu = (page: Page, name: RegExp) =>
  page.evaluate((name) => {
    const { sent, callbacks } = window as unknown as {
      sent: Record<
        string,
        { options: { items: { text: string; handler: { id: number } }[] } }
      >;
      callbacks: Map<number, (message: unknown) => void>;
    };
    const item = sent["plugin:menu|new"].options.items.find(({ text }) =>
      new RegExp(name).test(text),
    );
    callbacks.get(item!.handler.id)!({ index: 0, message: "" });
  }, name.source);

test("a word heard wrong is corrected from History", async ({ page }) => {
  await open(page, {
    add_word: DICTIONARY,
    "plugin:menu|new": [1, "menu"],
  });
  await page.getByText("History", { exact: true }).click();
  const text = page.getByText(ENTRY.transcription_text);
  await text.dblclick({ position: { x: 10, y: 10 } });
  await text.click({ button: "right", position: { x: 10, y: 10 } });
  await expect.poll(() => calls(page, "plugin:menu|popup")).toBe(1);
  await pickFromMenu(page, /^Correct “Move”…$/);
  const word = page.getByRole("textbox", { name: "Whenever Parrot hears" });
  await word.fill("Voyk");
  await word.press("Enter");
  await expect(word).toBeHidden();
  expect(await sent(page, "add_word")).toEqual({
    entry: { word: "Voyk", heard: ["Move"] },
  });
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

test("the keyboard goes back to the button after Escape", async ({ page }) => {
  await open(page, {
    get_dictionary: DICTIONARY,
  });
  const back = async (name: string) => {
    const button = page.getByRole("button", { name, exact: true });
    await button.focus();
    await page.keyboard.press("Enter");
    await expect(page.locator(":focus")).not.toHaveAccessibleName(name);
    await page.keyboard.press("Escape");
    await expect(button).toBeFocused();
  };
  await page.getByRole("button", { name: "Dictionary", exact: true }).click();
  await back("Edit");
  await back("Delete");
  await page.getByRole("button", { name: "History", exact: true }).click();
  await back("Delete");
  await back("Delete all");
});

test("the keyboard goes to Copy after a correction from History", async ({
  page,
}) => {
  await open(page, { "plugin:menu|new": [1, "menu"] });
  await page.getByRole("button", { name: "History", exact: true }).click();
  const text = page.getByText(ENTRY.transcription_text);
  const copy = page.getByRole("button", { name: "Copy", exact: true });
  const word = page.getByRole("textbox", { name: "Whenever Parrot hears" });
  for (const [time, key] of ["Escape", "Enter"].entries()) {
    await text.dblclick({ position: { x: 10, y: 10 } });
    await text.click({ button: "right", position: { x: 10, y: 10 } });
    await expect.poll(() => calls(page, "plugin:menu|popup")).toBe(time + 1);
    await pickFromMenu(page, /^Correct “Move”…$/);
    await word.fill("Voyk");
    await word.press(key);
    await expect(copy).toBeFocused();
  }
});
