import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ModelProgress } from "@/components/dictation/ModelProgress";
import { commands } from "@/bindings";
import AppIcon from "@/components/icons/AppIcon";
import { DoneMark } from "@/components/shared/DoneMark";
import { Button } from "@/components/ui/Button";
import { FAST_MODEL, pickModel, useModelChoice } from "@/lib/models/offered";
import { useModelStore } from "@/stores/modelStore";
import type { Permissions } from "./usePermissions";

const Step: React.FC<{
  title: string;
  detail: string;
  done: boolean;
  action?: React.ReactNode;
  below?: React.ReactNode;
}> = ({ title, detail, done, action, below }) => (
  <li className="px-[14px] py-[10px]">
    <div className="flex min-h-[34px] items-center justify-between gap-4">
      <div>
        <div className="text-sm font-medium leading-[1.35]">{title}</div>
        <div className="text-xs leading-[1.4] text-ink-2">{detail}</div>
      </div>
      {done ? <DoneMark /> : action}
    </div>
    {!done && below && <div className="mt-[8px]">{below}</div>}
  </li>
);

/**
 * What dictation needs, on one screen: the permissions and the model. Shown on
 * first run, and again if a permission is taken away. On the disk image Parrot
 * came in, it asks for no permission, only to be moved.
 */
export const SetupScreen: React.FC<{
  permissions: Permissions;
  inDiskImage: boolean;
  onDone: () => void;
}> = ({ permissions, inDiskImage, onDone }) => {
  const { t } = useTranslation();
  const model = useModelChoice();
  const initialized = useModelStore((s) => s.initialized);
  // macOS ties the permission to a build's signature, so after an update the
  // switch can be on for the old one. Once asked, say how to get past that.
  const [accessibilityAsked, setAccessibilityAsked] = useState(false);
  // Null until it is known, so that the text doesn't change on screen.
  const [renamed, setRenamed] = useState<boolean | null>(null);

  useEffect(() => {
    commands
      .isJustRenamed()
      .then(setRenamed)
      .catch(() => setRenamed(false));
  }, []);

  // The model starts downloading by itself, or is taken from disk.
  useEffect(() => {
    if (!initialized) return;
    const { currentModel, models } = useModelStore.getState();
    if (currentModel) return;
    void pickModel(models.find((m) => m.is_downloaded)?.id ?? FAST_MODEL);
  }, [initialized]);

  const ask = (
    status: Permissions["microphone"],
    request: () => Promise<void>,
    label: string,
  ) =>
    !inDiskImage && (
      <Button
        size="sm"
        className="shrink-0"
        variant={status === "waiting" ? "secondary" : "primary"}
        onClick={() => void request()}
      >
        {label}
      </Button>
    );

  if (renamed === null) return null;

  return (
    <main className="flex h-full flex-col px-[22px] pb-[22px]">
      <div className="flex flex-1 flex-col items-center justify-center">
        <AppIcon size={64} />
        <h1 className="mt-[16px] text-center text-xl font-semibold leading-[1.25]">
          {t(
            inDiskImage
              ? "errors.moveToApplicationsTitle"
              : renamed
                ? "app.setup.renamedTitle"
                : "app.setup.title",
          )}
        </h1>
        <p className="mt-[6px] text-center text-sm leading-[1.4] text-ink-2">
          {t(
            inDiskImage
              ? "app.setup.moveDetail"
              : renamed
                ? "app.setup.renamedDetail"
                : "app.setup.detail",
          )}
        </p>
        <ul className="mt-[22px] w-full divide-y divide-line rounded-[10px] border border-line bg-card">
          <Step
            title={t("app.microphone")}
            detail={t("app.setup.microphone")}
            done={permissions.microphone === "granted"}
            action={ask(
              permissions.microphone,
              permissions.requestMicrophone,
              t(
                permissions.microphoneAsked
                  ? "app.setup.openSettings"
                  : "app.setup.continue",
              ),
            )}
          />
          {permissions.platform === "macos" && (
            <Step
              title={t("app.setup.accessibilityTitle")}
              detail={t(
                accessibilityAsked
                  ? "app.setup.accessibilityStuck"
                  : "app.setup.accessibility",
              )}
              done={permissions.accessibility === "granted"}
              action={ask(
                permissions.accessibility,
                () => {
                  setAccessibilityAsked(true);
                  return permissions.requestAccessibility();
                },
                t("app.setup.continue"),
              )}
            />
          )}
          <Step
            title={t("app.model.title")}
            detail={t("app.setup.model")}
            done={model.usable}
            below={<ModelProgress />}
          />
        </ul>
      </div>
      <Button
        size="lg"
        className="w-full"
        disabled={!permissions.allGranted || !model.usable}
        onClick={onDone}
      >
        {t("app.setup.done")}
      </Button>
    </main>
  );
};
