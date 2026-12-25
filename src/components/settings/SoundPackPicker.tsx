import React from "react";
import { useTranslation } from "react-i18next";
import { PlayIcon } from "lucide-react";
import type { SoundTheme } from "@/bindings";
import { SettingContainer } from "../ui/SettingContainer";
import { useSettingsStore } from "../../stores/settingsStore";
import { useSettings } from "../../hooks/useSettings";

/** The packs offered to everyone. Marimba, Pop and Custom have no recorded
 * licence or need hand-placed files: they are only listed while selected. */
const PICKER_PACKS: SoundTheme[] = ["bois", "synthe", "minimal"];

const ARROW_STEPS: Record<string, number> = {
  ArrowRight: 1,
  ArrowDown: 1,
  ArrowLeft: -1,
  ArrowUp: -1,
};

export const SoundPackPicker: React.FC<{ disabled?: boolean }> = ({
  disabled = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting } = useSettings();
  const previewSoundPack = useSettingsStore((state) => state.previewSoundPack);
  const selected = getSetting("sound_theme") ?? "marimba";
  const packs = PICKER_PACKS.includes(selected)
    ? PICKER_PACKS
    : [...PICKER_PACKS, selected];

  /** Arrows move focus and choice together, like a native radio group. */
  const handleArrows = (
    event: React.KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    const step = ARROW_STEPS[event.key];
    if (!step || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const next = (index + step + packs.length) % packs.length;
    // Focus first: a pack outside the list unmounts once it is not chosen.
    event.currentTarget
      .closest("[role=radiogroup]")
      ?.querySelectorAll<HTMLButtonElement>("[role=radio]")
      [next]?.focus();
    updateSetting("sound_theme", packs[next]);
  };

  return (
    <SettingContainer
      title={t("settings.sound.pack.title")}
      description={t("settings.sound.pack.description")}
      descriptionMode="tooltip"
      grouped
      layout="horizontal"
      disabled={disabled}
    >
      <div
        role="radiogroup"
        aria-label={t("settings.sound.pack.title")}
        className="flex flex-wrap justify-end gap-2"
      >
        {packs.map((pack, index) => {
          const label = t(`settings.sound.pack.packs.${pack}`);
          const isSelected = pack === selected;
          // Tab only stops on the chosen pack, then on its preview button.
          const tabIndex = isSelected ? 0 : -1;
          return (
            <div
              key={pack}
              className={`flex items-center rounded-lg border text-sm transition-colors ${
                isSelected
                  ? "border-logo-primary bg-logo-primary/20"
                  : "border-mid-gray/20 bg-mid-gray/10"
              } ${disabled ? "opacity-50" : ""}`}
            >
              <button
                type="button"
                role="radio"
                aria-checked={isSelected}
                tabIndex={tabIndex}
                disabled={disabled}
                onClick={() => updateSetting("sound_theme", pack)}
                onKeyDown={(event) => handleArrows(event, index)}
                className="py-1 ps-3 pe-1 font-medium cursor-pointer disabled:cursor-not-allowed"
              >
                {label}
              </button>
              <button
                type="button"
                tabIndex={tabIndex}
                disabled={disabled}
                onClick={() => previewSoundPack(pack)}
                title={t("settings.sound.pack.preview", { pack: label })}
                aria-label={t("settings.sound.pack.preview", { pack: label })}
                className="p-1.5 pe-2 rounded-e-lg cursor-pointer hover:text-logo-primary disabled:cursor-not-allowed"
              >
                <PlayIcon className="h-3.5 w-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </SettingContainer>
  );
};
