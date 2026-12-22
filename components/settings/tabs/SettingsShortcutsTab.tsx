import React, { useCallback, useEffect, useMemo, useState } from "react";
import { ArrowRight, Ban, Plus, RotateCcw, X } from "lucide-react";
import type { HotkeyScheme, KeyBinding } from "../../../domain/models";
import { keyEventToString } from "../../../domain/models";
import { useI18n } from "../../../application/i18n/I18nProvider";
import { cn } from "../../../lib/utils";
import { Button } from "../../ui/button";
import { useSettingsFocus } from "../SettingsFocusContext";
import { SectionHeader, Select, SettingsAnchor, SettingsTabContent, SettingRow, Toggle } from "../settings-ui";
import { isAppLockOverlayActive } from '../../../infrastructure/appLockOverlayDom';

export default function SettingsShortcutsTab(props: {
  hotkeyScheme: HotkeyScheme;
  setHotkeyScheme: (scheme: HotkeyScheme) => void;
  shellOnlyTabNumberShortcuts: boolean;
  setShellOnlyTabNumberShortcuts: (enabled: boolean) => void;
  showTabNumberBadges: boolean;
  setShowTabNumberBadges: (enabled: boolean) => void;
  disableTerminalFontZoom: boolean;
  setDisableTerminalFontZoom: (enabled: boolean) => void;
  keyBindings: KeyBinding[];
  updateKeyBinding?: (bindingId: string, scheme: "mac" | "pc", newKey: string) => void;
  addKeyBindingExtra?: (bindingId: string, scheme: "mac" | "pc", newKey: string) => void;
  updateKeyBindingExtra?: (bindingId: string, index: number, scheme: "mac" | "pc", newKey: string) => void;
  removeKeyBindingExtra?: (bindingId: string, index: number) => void;
  resetKeyBinding?: (bindingId: string, scheme?: "mac" | "pc") => void;
  resetAllKeyBindings: () => void;
  setIsHotkeyRecording?: (isRecording: boolean) => void;
}) {
  const {
    hotkeyScheme,
    setHotkeyScheme,
    shellOnlyTabNumberShortcuts,
    setShellOnlyTabNumberShortcuts,
    showTabNumberBadges,
    setShowTabNumberBadges,
    disableTerminalFontZoom,
    setDisableTerminalFontZoom,
    keyBindings,
    updateKeyBinding,
    addKeyBindingExtra,
    updateKeyBindingExtra,
    removeKeyBindingExtra,
    resetKeyBinding,
    resetAllKeyBindings,
    setIsHotkeyRecording,
  } = props;
  const { t } = useI18n();
  const { requestFocus } = useSettingsFocus();

  const [recordingBindingId, setRecordingBindingId] = useState<string | null>(null);
  const [recordingScheme, setRecordingScheme] = useState<"mac" | "pc" | null>(null);
  // index -1 records a new secondary chord, >= 0 re-records an existing one
  const [recordingExtra, setRecordingExtra] = useState<{ bindingId: string; index: number } | null>(null);

  const cancelRecording = useCallback(() => {
    setRecordingBindingId(null);
    setRecordingScheme(null);
    setRecordingExtra(null);
  }, []);

  const getSpecialSuffix = useCallback(
    (bindingId: string): string | null => {
      const binding = keyBindings.find((b) => b.id === bindingId);
      if (!binding) return null;
      const currentKey = hotkeyScheme === "mac" ? binding.mac : binding.pc;
      if (currentKey.includes("[1...9]")) return "[1...9]";
      if (currentKey.includes("arrows")) return "arrows";
      return null;
    },
    [keyBindings, hotkeyScheme],
  );

  const commitShortcut = useCallback((keyString: string) => {
    if (!recordingBindingId || !recordingScheme) return;
    if (recordingExtra && recordingExtra.bindingId === recordingBindingId) {
      if (recordingExtra.index < 0) {
        addKeyBindingExtra?.(recordingBindingId, recordingScheme, keyString);
      } else {
        updateKeyBindingExtra?.(recordingBindingId, recordingExtra.index, recordingScheme, keyString);
      }
    } else {
      updateKeyBinding?.(recordingBindingId, recordingScheme, keyString);
    }
    cancelRecording();
  }, [
    addKeyBindingExtra,
    cancelRecording,
    recordingBindingId,
    recordingExtra,
    recordingScheme,
    updateKeyBinding,
    updateKeyBindingExtra,
  ]);

  useEffect(() => {
    if (!recordingBindingId || !recordingScheme) return;

    const specialSuffix = getSpecialSuffix(recordingBindingId);
    let pendingModifierBinding: string | null = null;

    const handleKeyDown = (e: KeyboardEvent) => {
      // Skip while app lock overlay is up so password keys never bind (Codex P2).
      if (isAppLockOverlayActive()) return;
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        cancelRecording();
        return;
      }

      if (specialSuffix) {
        const parts: string[] = [];
        if (recordingScheme === "mac") {
          if (e.metaKey) parts.push("⌘");
          if (e.ctrlKey) parts.push("⌃");
          if (e.altKey) parts.push("⌥");
          if (e.shiftKey) parts.push("Shift");
        } else {
          if (e.ctrlKey) parts.push("Ctrl");
          if (e.altKey) parts.push("Alt");
          if (e.shiftKey) parts.push("Shift");
          if (e.metaKey) parts.push("Win");
        }

        const modifierString = parts.length > 0 ? `${parts.join(" + ")} + ` : "";
        const fullKeyString = modifierString + specialSuffix;

        if (["Meta", "Control", "Alt", "Shift"].includes(e.key)) {
          pendingModifierBinding = fullKeyString;
          return;
        }

        commitShortcut(fullKeyString);
        return;
      }

      if (["Meta", "Control", "Alt", "Shift"].includes(e.key)) return;
      const keyString = keyEventToString(e, recordingScheme === "mac");
      commitShortcut(keyString);
    };

    const handleKeyUp = (e: KeyboardEvent) => {
      if (!specialSuffix || !pendingModifierBinding || isAppLockOverlayActive()) return;
      if (!["Meta", "Control", "Alt", "Shift"].includes(e.key)) return;
      e.preventDefault();
      e.stopPropagation();
      // Wait for release so a modifier-only editor can capture Ctrl+Alt, etc.
      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      commitShortcut(pendingModifierBinding);
    };

    const handleClick = () => {
      cancelRecording();
    };

    const timer = setTimeout(() => {
      window.addEventListener("click", handleClick, true);
    }, 100);

    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("keyup", handleKeyUp, true);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("keyup", handleKeyUp, true);
      window.removeEventListener("click", handleClick, true);
    };
  }, [recordingBindingId, recordingScheme, commitShortcut, cancelRecording, getSpecialSuffix]);

  useEffect(() => {
    const isRecording = Boolean(recordingBindingId && recordingScheme);
    setIsHotkeyRecording?.(isRecording);
    return () => {
      setIsHotkeyRecording?.(false);
    };
  }, [recordingBindingId, recordingScheme, setIsHotkeyRecording]);

  const categories = useMemo(() => ["tabs", "terminal", "navigation", "app", "sftp"] as const, []);

  return (
    <SettingsTabContent value="shortcuts">
      <Button
        type="button"
        variant="outline"
        size="sm"
        onClick={() => requestFocus({ tab: "system", anchorId: "system-global-hotkey-toggle" })}
      >
        {t("settings.globalHotkey.title")}
        <ArrowRight size={14} className="ml-2" aria-hidden="true" />
      </Button>
      <SectionHeader title={t("settings.shortcuts.section.scheme")} />
      <div className="space-y-0 divide-y divide-border rounded-lg border bg-card px-4">
        <SettingRow
          anchorId="shortcuts-scheme"
          label={t("settings.shortcuts.scheme.label")}
          description={t("settings.shortcuts.scheme.desc")}
        >
          <Select
            value={hotkeyScheme}
            options={[
              { value: "disabled", label: t("settings.shortcuts.scheme.disabled") },
              { value: "mac", label: t("settings.shortcuts.scheme.mac") },
              { value: "pc", label: t("settings.shortcuts.scheme.pc") },
            ]}
            onChange={(v) => setHotkeyScheme(v as HotkeyScheme)}
            className="w-32"
          />
        </SettingRow>
        <SettingRow
          anchorId="shortcuts-disable-terminal-font-zoom"
          label={t("settings.shortcuts.disableTerminalFontZoom.label")}
          description={t("settings.shortcuts.disableTerminalFontZoom.desc")}
        >
          <Toggle
            checked={disableTerminalFontZoom}
            onChange={setDisableTerminalFontZoom}
          />
        </SettingRow>
        <SettingRow
          anchorId="shortcuts-shell-only-tab-numbers"
          label={t("settings.shortcuts.shellOnlyTabNumberShortcuts.label")}
          description={t("settings.shortcuts.shellOnlyTabNumberShortcuts.desc")}
        >
          <Toggle
            checked={shellOnlyTabNumberShortcuts}
            onChange={setShellOnlyTabNumberShortcuts}
          />
        </SettingRow>
        <SettingRow
          anchorId="shortcuts-show-tab-number-badges"
          label={t("settings.shortcuts.showTabNumberBadges.label")}
          description={t("settings.shortcuts.showTabNumberBadges.desc")}
        >
          <Toggle
            checked={showTabNumberBadges}
            onChange={setShowTabNumberBadges}
          />
        </SettingRow>
      </div>

      {hotkeyScheme !== "disabled" && (
        <>
          <div className="flex items-center justify-between">
            <SectionHeader
              title={t("settings.shortcuts.section.custom")}
              className="mb-0"
              anchorId="shortcuts-section-custom"
            />
            <Button
              variant="ghost"
              size="sm"
              onClick={resetAllKeyBindings}
              className="text-xs gap-1"
            >
              <RotateCcw size={12} /> {t("settings.shortcuts.resetAll")}
            </Button>
          </div>

          {categories.map((category) => {
            const categoryBindings = keyBindings.filter((kb) => kb.category === category && !kb.extraOf);
            if (categoryBindings.length === 0) return null;
            return (
              <div key={category}>
                <h4 className="text-xs font-medium text-muted-foreground uppercase tracking-wide mb-2">
                  {t(`settings.shortcuts.category.${category}`)}
                </h4>
                <div className="space-y-0 divide-y divide-border rounded-lg border bg-card">
                  {categoryBindings.map((binding) => {
                    const currentKey = hotkeyScheme === "mac" ? binding.mac : binding.pc;
                    const specialSuffix = currentKey.includes("[1...9]")
                      ? "[1...9]"
                      : currentKey.includes("arrows")
                        ? "arrows"
                        : null;
                    const isSpecialBinding = !!specialSuffix;

                    const modifierPrefix = isSpecialBinding
                      ? currentKey.replace(specialSuffix!, "").trim().replace(/\+\s*$/, "").trim()
                      : null;

                    const scheme = hotkeyScheme === "mac" ? "mac" : "pc";
                    const extras = keyBindings
                      .filter((kb) => kb.extraOf === binding.id)
                      .map((kb) => ({ binding: kb, index: Number(kb.id.split("::extra-")[1]) }));
                    const isRecordingThis = recordingBindingId === binding.id && !recordingExtra;

                    return (
                      <div key={binding.id}>
                        <div className="flex items-center justify-between px-4 py-2">
                          <span className="text-sm">{t(`settings.shortcuts.binding.${binding.id}`) !== `settings.shortcuts.binding.${binding.id}` ? t(`settings.shortcuts.binding.${binding.id}`) : binding.label}</span>
                          <div className="flex items-center gap-2">
                            {isSpecialBinding ? (
                              <div className="flex items-center gap-1">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setRecordingExtra(null);
                                    setRecordingBindingId(binding.id);
                                    setRecordingScheme(scheme);
                                  }}
                                  className={cn(
                                    "px-2 py-1 text-xs font-mono rounded border transition-colors min-w-[60px] text-center",
                                    isRecordingThis
                                      ? "border-primary bg-primary/10 animate-pulse"
                                      : "border-border hover:border-primary/50",
                                  )}
                                >
                                  {isRecordingThis
                                    ? t("settings.shortcuts.recording")
                                    : modifierPrefix || t("settings.shortcuts.none")}
                                </button>
                                <span className="text-xs text-muted-foreground">+</span>
                                <span className="px-2 py-1 text-xs font-mono rounded border border-border bg-muted/30 text-muted-foreground">
                                  {specialSuffix}
                                </span>
                              </div>
                            ) : (
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setRecordingExtra(null);
                                  setRecordingBindingId(binding.id);
                                  setRecordingScheme(scheme);
                                }}
                                className={cn(
                                  "px-2 py-1 text-xs font-mono rounded border transition-colors min-w-[80px] text-center",
                                  isRecordingThis
                                    ? "border-primary bg-primary/10 animate-pulse"
                                    : "border-border hover:border-primary/50",
                                )}
                              >
                                {isRecordingThis
                                  ? t("settings.shortcuts.recording")
                                  : currentKey === "Disabled"
                                    ? t("settings.shortcuts.scheme.disabled")
                                    : currentKey || t("settings.shortcuts.scheme.disabled")}
                              </button>
                            )}
                            {!isSpecialBinding && (
                              <button
                                onClick={() => updateKeyBinding?.(binding.id, scheme, "Disabled")}
                                className="p-1 hover:bg-muted rounded"
                                aria-label={t("settings.shortcuts.setDisabled")}
                              >
                                <Ban size={12} />
                              </button>
                            )}
                            {!isSpecialBinding && (
                              <button
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setRecordingExtra({ bindingId: binding.id, index: -1 });
                                  setRecordingBindingId(binding.id);
                                  setRecordingScheme(scheme);
                                }}
                                className="p-1 hover:bg-muted rounded"
                                aria-label={t("settings.shortcuts.addExtra")}
                                title={t("settings.shortcuts.addExtra")}
                              >
                                {recordingExtra?.bindingId === binding.id && recordingExtra.index === -1
                                  ? <span role="status" className="px-1 text-xs font-mono text-primary">{t("settings.shortcuts.recording")}</span>
                                  : <Plus size={12} />}
                              </button>
                            )}
                            <button
                              onClick={() => resetKeyBinding?.(binding.id, scheme)}
                              className="p-1 hover:bg-muted rounded"
                              aria-label={t("settings.shortcuts.resetToDefault")}
                            >
                              <RotateCcw size={12} />
                            </button>
                          </div>
                        </div>
                        {extras.map(({ binding: extraBinding, index }) => {
                          const extraKey = hotkeyScheme === "mac" ? extraBinding.mac : extraBinding.pc;
                          const isRecordingExtra = recordingBindingId === binding.id
                            && recordingExtra?.bindingId === binding.id
                            && recordingExtra.index === index;
                          return (
                            <div key={extraBinding.id} className="flex items-center justify-between bg-muted/20 px-4 py-2">
                              <span className="pl-4 text-xs text-muted-foreground">
                                {t("settings.shortcuts.additional")}
                              </span>
                              <div className="flex items-center gap-2">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setRecordingExtra({ bindingId: binding.id, index });
                                    setRecordingBindingId(binding.id);
                                    setRecordingScheme(scheme);
                                  }}
                                  className={cn(
                                    "px-2 py-1 text-xs font-mono rounded border transition-colors min-w-[80px] text-center",
                                    isRecordingExtra
                                      ? "border-primary bg-primary/10 animate-pulse"
                                      : "border-border hover:border-primary/50",
                                  )}
                                >
                                  {isRecordingExtra
                                    ? t("settings.shortcuts.recording")
                                    : extraKey === "Disabled" || !extraKey
                                      ? t("settings.shortcuts.none")
                                      : extraKey}
                                </button>
                                <button
                                  onClick={() => removeKeyBindingExtra?.(binding.id, index)}
                                  className="p-1 hover:bg-muted rounded"
                                  aria-label={t("settings.shortcuts.removeExtra")}
                                  title={t("settings.shortcuts.removeExtra")}
                                >
                                  <X size={12} />
                                </button>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })}
        </>
      )}
      {hotkeyScheme === "disabled" && (
        <SettingsAnchor anchorId="shortcuts-section-custom" />
      )}
    </SettingsTabContent>
  );
}
