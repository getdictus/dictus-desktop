import { useSettings } from "@/hooks/useSettings";
import { useOsType } from "@/hooks/useOsType";
import { formatKeyCombination } from "@/lib/utils/keyboard";

/** The transcription shortcut as the user reads it, e.g. "Option + Space". */
export const useShortcutLabel = () => {
  const { settings } = useSettings();
  const osType = useOsType();
  const binding = settings?.bindings?.transcribe?.current_binding ?? "";
  return {
    shortcut: formatKeyCombination(binding, osType),
    pushToTalk: settings?.push_to_talk ?? false,
  };
};
