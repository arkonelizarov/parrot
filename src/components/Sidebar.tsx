import React from "react";
import { useTranslation } from "react-i18next";
import {
  Cpu,
  FlaskConical,
  History,
  Info,
  Mic,
  SlidersHorizontal,
  Sparkles,
  Volume2,
  type LucideIcon,
} from "lucide-react";
import ModelSelector from "./model-selector";
import NoticeChip from "./footer/NoticeChip";
import TranscriptionStatus from "./footer/TranscriptionStatus";
import { useSettings } from "../hooks/useSettings";
import type { AppSettings } from "@/bindings";
import {
  GeneralSettings,
  AdvancedSettings,
  HistorySettings,
  AboutSettings,
  PostProcessingSettings,
  ModelsSettings,
  SoundSettings,
} from "./settings";

export type SidebarSection = keyof typeof SECTIONS_CONFIG;

interface SectionConfig {
  labelKey: string;
  icon: LucideIcon;
  /** `null` when App renders the section itself (Debug, with its handlers). */
  component: React.ComponentType | null;
  enabled: (settings: AppSettings | null) => boolean;
}

export const SECTIONS_CONFIG = {
  general: {
    labelKey: "sidebar.general",
    icon: Mic,
    component: GeneralSettings,
    enabled: () => true,
  },
  history: {
    labelKey: "sidebar.history",
    icon: History,
    component: HistorySettings,
    enabled: () => true,
  },
  models: {
    labelKey: "sidebar.models",
    icon: Cpu,
    component: ModelsSettings,
    enabled: () => true,
  },
  sound: {
    labelKey: "settings.sound.title",
    icon: Volume2,
    component: SoundSettings,
    enabled: () => true,
  },
  postprocessing: {
    labelKey: "sidebar.postProcessing",
    icon: Sparkles,
    component: PostProcessingSettings,
    enabled: (settings) => settings?.post_process_enabled ?? false,
  },
  advanced: {
    labelKey: "sidebar.advanced",
    icon: SlidersHorizontal,
    component: AdvancedSettings,
    enabled: () => true,
  },
  debug: {
    labelKey: "sidebar.debug",
    icon: FlaskConical,
    component: null,
    enabled: (settings) => settings?.debug_mode ?? false,
  },
  about: {
    labelKey: "sidebar.about",
    icon: Info,
    component: AboutSettings,
    enabled: () => true,
  },
} as const satisfies Record<string, SectionConfig>;

interface SidebarProps {
  activeSection: SidebarSection;
  onSectionChange: (section: SidebarSection) => void;
}

/** The source list: sections above, the model and what needs attention below. */
export const Sidebar: React.FC<SidebarProps> = ({
  activeSection,
  onSectionChange,
}) => {
  const { t } = useTranslation();
  const { settings } = useSettings();

  const availableSections = Object.entries(SECTIONS_CONFIG)
    .filter(([_, config]) => config.enabled(settings))
    .map(([id, config]) => ({ id: id as SidebarSection, ...config }));

  return (
    <div className="relative z-10 flex h-full w-[196px] shrink-0 flex-col border-e border-line bg-sidebar">
      {/* Room for the traffic lights, which sit on the sidebar. */}
      <div data-tauri-drag-region className="h-3 shrink-0 mac:h-[46px]" />
      <nav className="flex min-h-0 flex-1 flex-col gap-[2px] overflow-y-auto px-[10px]">
        {availableSections.map((section) => {
          const Icon = section.icon;
          const isActive = activeSection === section.id;

          return (
            <button
              key={section.id}
              type="button"
              aria-current={isActive ? "page" : undefined}
              className={`flex h-[30px] w-full shrink-0 cursor-default items-center gap-[8px] rounded-[7px] px-[8px] text-start text-sm focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
                isActive ? "bg-line font-medium" : "hover:bg-wash"
              }`}
              onClick={() => onSectionChange(section.id)}
            >
              <Icon
                size={16}
                strokeWidth={1.75}
                className="shrink-0"
                aria-hidden="true"
              />
              <span className="truncate" title={t(section.labelKey)}>
                {t(section.labelKey)}
              </span>
            </button>
          );
        })}
      </nav>
      <div className="flex shrink-0 flex-col items-start gap-[8px] px-[18px] py-[14px] text-xs text-ink-2">
        <NoticeChip />
        <TranscriptionStatus onShowHistory={() => onSectionChange("history")} />
        <ModelSelector />
      </div>
    </div>
  );
};
