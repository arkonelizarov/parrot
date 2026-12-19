import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { Dropdown } from "@/components/ui/Dropdown";
import { useSettings } from "@/hooks/useSettings";
import { useUnsavedInput } from "@/hooks/useUnsavedInput";
import { useSettingsStore } from "@/stores/settingsStore";

const ERRORS: Record<string, string> = {
  "unknown-key": "app.ai.unknownKey",
  rejected: "app.ai.rejected",
  "not-saved": "app.ai.notSaved",
  "not-removed": "app.ai.notRemoved",
};

/** The user's own AI key, which the two AI shortcuts need. */
export const AiKey: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const refreshSettings = useSettingsStore((s) => s.refreshSettings);
  const fetchModels = useSettingsStore((s) => s.fetchPostProcessModels);
  const updateModel = useSettingsStore((s) => s.updatePostProcessModel);
  const options = useSettingsStore((s) => s.postProcessModelOptions);
  const [key, setKey] = useState("");
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useUnsavedInput(key !== "");
  // Such as one that couldn't be deleted.
  const [unused, setUnused] = useState(false);
  const enabled = getSetting("post_process_enabled") ?? false;

  useEffect(() => {
    if (enabled || checking) return;
    commands
      .hasUnusedAiKey()
      .then(setUnused)
      .catch((e) => console.warn("Failed to look for a key:", e));
  }, [enabled, checking]);

  const save = async (value: string) => {
    setChecking(true);
    setError(null);
    const result = await commands.setAiKey(value);
    if (result.status === "ok") setKey("");
    else setError(ERRORS[result.error] ?? "app.ai.unreachable");
    await refreshSettings();
    setChecking(false);
  };

  const providerId = getSetting("post_process_provider_id") ?? "";
  if (enabled) {
    const provider = getSetting("post_process_providers")?.find(
      (p) => p.id === providerId,
    );
    const model = getSetting("post_process_models")?.[providerId] ?? "";
    const models = options[providerId]?.length ? options[providerId] : [model];
    return (
      <div className="flex min-h-[44px] items-center justify-between gap-4 px-[14px] py-[6px]">
        <span className="min-w-0 truncate text-xs text-ink-2">
          {t("app.ai.sentTo", { name: provider?.label ?? providerId })}
        </span>
        <div className="flex shrink-0 items-center gap-[10px]">
          <Dropdown
            className="max-w-[170px]"
            label={t("app.ai.model")}
            selectedValue={model}
            placeholder={model}
            onOpen={() => void fetchModels(providerId)}
            onSelect={(id) => void updateModel(providerId, id)}
            options={models.map((id) => ({ value: id, label: id }))}
          />
          <Button
            variant="secondary"
            size="sm"
            disabled={checking}
            onClick={() => void save("")}
          >
            {t("app.ai.remove")}
          </Button>
        </div>
      </div>
    );
  }

  return (
    <form
      className="px-[14px] py-[10px]"
      onSubmit={(e) => {
        e.preventDefault();
        if (key.trim()) void save(key);
      }}
    >
      <div className="flex items-center gap-[8px]">
        <input
          type="password"
          value={key}
          onChange={(e) => {
            setKey(e.target.value);
            setError(null);
          }}
          placeholder={t("app.ai.placeholder")}
          aria-label={t("app.ai.placeholder")}
          aria-describedby="ai-key-note"
          autoComplete="off"
          spellCheck={false}
          className="h-[28px] min-w-0 flex-1 select-text rounded-[7px] border border-line bg-background px-[9px] text-sm placeholder:text-ink-2 focus:border-logo-primary focus:outline-none focus:ring-1 focus:ring-logo-primary"
        />
        <Button type="submit" disabled={checking || !key.trim()}>
          {t(checking ? "app.ai.checking" : "app.ai.save")}
        </Button>
      </div>
      <p
        id="ai-key-note"
        role="status"
        className={`mt-[6px] text-xs leading-[1.4] ${error ? "text-error" : "text-ink-2"}`}
      >
        {t(error ?? "app.ai.note")}
      </p>
      {unused && (
        <div className="mt-[8px] flex items-center justify-between gap-4 text-xs text-ink-2">
          <span>{t("app.ai.unused")}</span>
          <Button
            variant="secondary"
            size="sm"
            disabled={checking}
            onClick={() => void save("")}
          >
            {t("app.ai.remove")}
          </Button>
        </div>
      )}
    </form>
  );
};
