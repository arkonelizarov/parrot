import React from "react";
import { useTranslation } from "react-i18next";

interface SettingsPageProps {
  titleKey: string;
  children: React.ReactNode;
}

/** A section's page: its title, then its groups. */
export const SettingsPage: React.FC<SettingsPageProps> = ({
  titleKey,
  children,
}) => {
  const { t } = useTranslation();
  return (
    <div className="mx-auto w-full max-w-3xl space-y-5">
      <h1 className="px-1 text-xl font-semibold">{t(titleKey)}</h1>
      {children}
    </div>
  );
};
