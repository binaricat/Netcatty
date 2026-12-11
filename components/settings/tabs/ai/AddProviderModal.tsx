import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ExternalLink, Gift, Plus, Search, Sparkles, X } from "lucide-react";
import type { AIProviderId } from "../../../../infrastructure/ai/types";
import { PROVIDER_PRESETS } from "../../../../infrastructure/ai/types";
import {
  PROVIDER_CATALOG,
  PROVIDER_CATALOG_CATEGORY_ORDER,
  countProviderCatalogByTab,
  filterProviderCatalog,
  groupProviderCatalog,
  type ProviderCatalogEntry,
  type ProviderPickerTab,
} from "../../../../domain/aiProviderCatalog";
import { useI18n } from "../../../../application/i18n/I18nProvider";
import { Button } from "../../../ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "../../../ui/dialog";
import { Tooltip, TooltipContent, TooltipTrigger } from "../../../ui/tooltip";
import { cn } from "../../../../lib/utils";
import { ProviderIconBadge } from "./ProviderIconBadge";
import { getBridge } from "./types";

export const ADD_PROVIDER_MODAL_CONTENT_CLASS =
  "w-[calc(100vw-2rem)] max-w-[760px] h-[min(560px,82vh)] p-0 gap-0 overflow-hidden flex flex-col rounded-xl border-border/80 bg-background";

function openExternalUrl(url: string): void {
  if (!url.startsWith("https://")) return;
  const bridge = getBridge();
  if (bridge?.openExternal) {
    void bridge.openExternal(url);
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

function getCategoryLabelKey(tab: ProviderPickerTab): string {
  switch (tab) {
    case "all":
      return "ai.providers.modal.category.all";
    case "sponsor":
      return "ai.providers.modal.category.sponsor";
    case "official":
      return "ai.providers.modal.category.official";
    case "gateway":
      return "ai.providers.modal.category.gateway";
    case "cn":
      return "ai.providers.modal.category.cn";
    case "local_custom":
      return "ai.providers.modal.category.localCustom";
  }
}

export interface AddProviderModalProps {
  onAdd: (providerId: AIProviderId) => void;
  configuredProviderIds?: readonly AIProviderId[];
}

export const AddProviderModal: React.FC<AddProviderModalProps> = ({
  onAdd,
  configuredProviderIds,
}) => {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [activeTab, setActiveTab] = useState<ProviderPickerTab>("all");
  const searchInputRef = useRef<HTMLInputElement>(null);

  const configuredSet = useMemo(
    () => new Set<AIProviderId>(configuredProviderIds ?? []),
    [configuredProviderIds],
  );

  // Reset transient state and focus search input when opening.
  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveTab("all");
    const frame = window.requestAnimationFrame(() => {
      searchInputRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(frame);
  }, [open]);

  // Cmd/Ctrl+F focuses search inside the open modal.
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f") {
        event.preventDefault();
        event.stopPropagation();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open]);

  const resolveDisplayName = useCallback(
    (entry: ProviderCatalogEntry): string =>
      entry.nameKey ? t(entry.nameKey) : PROVIDER_PRESETS[entry.providerId].name,
    [t],
  );

  const resolveSubtitle = useCallback(
    (entry: ProviderCatalogEntry): string => {
      if (entry.sponsorTaglineKey) return t(entry.sponsorTaglineKey);
      if (entry.subtitleKey) return t(entry.subtitleKey);
      return entry.domain;
    },
    [t],
  );

  const matchingEntries = useMemo(
    () =>
      filterProviderCatalog(PROVIDER_CATALOG, query, PROVIDER_PRESETS, (entry) => ({
        displayName: resolveDisplayName(entry),
        subtitle: resolveSubtitle(entry),
        description: entry.sponsorDescriptionKey ? t(entry.sponsorDescriptionKey) : undefined,
        categoryLabel: t(getCategoryLabelKey(entry.category)),
      })),
    [query, resolveDisplayName, resolveSubtitle, t],
  );

  const tabCounts = useMemo(
    () => countProviderCatalogByTab(matchingEntries),
    [matchingEntries],
  );

  const visibleSections = useMemo(() => {
    const scoped =
      activeTab === "all"
        ? matchingEntries
        : matchingEntries.filter((entry) => entry.category === activeTab);
    return groupProviderCatalog(scoped);
  }, [activeTab, matchingEntries]);

  const handleSelectProvider = useCallback(
    (providerId: AIProviderId) => {
      onAdd(providerId);
      setOpen(false);
    },
    [onAdd],
  );

  const isSearching = query.trim().length > 0;
  const navTabs: readonly ProviderPickerTab[] = ["all", ...PROVIDER_CATALOG_CATEGORY_ORDER];

  return (
    <>
      <Button
        variant="outline"
        size="sm"
        onClick={() => setOpen(true)}
        className="gap-1.5"
      >
        <Plus size={14} />
        {t("ai.providers.add")}
      </Button>

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent
          overlayClassName="bg-black/60 backdrop-blur-[2px]"
          className={ADD_PROVIDER_MODAL_CONTENT_CLASS}
        >
          {/* Header + Search */}
          <DialogHeader className="px-5 pt-4 pb-3 pr-12 border-b border-border/60 shrink-0 space-y-2.5 text-left">
            <DialogTitle className="text-[15px] font-semibold leading-snug">
              {t("ai.providers.modal.title")}
            </DialogTitle>

            <div className="relative">
              <Search
                size={14}
                className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted-foreground"
              />
              <input
                ref={searchInputRef}
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape" && query) {
                    e.preventDefault();
                    e.stopPropagation();
                    setQuery("");
                  }
                }}
                placeholder={t("ai.providers.modal.searchPlaceholder")}
                aria-label={t("ai.providers.modal.searchPlaceholder")}
                className="w-full h-9 rounded-lg border border-input/80 bg-muted/25 pl-9 pr-8 text-sm placeholder:text-muted-foreground/80 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring focus-visible:bg-background transition-colors"
              />
              {query && (
                <button
                  type="button"
                  onClick={() => {
                    setQuery("");
                    searchInputRef.current?.focus();
                  }}
                  aria-label={t("ai.providers.modal.clearSearch")}
                  className="absolute right-2 top-1/2 -translate-y-1/2 flex h-6 w-6 items-center justify-center rounded-md text-muted-foreground hover:bg-muted hover:text-foreground transition-colors"
                >
                  <X size={13} />
                </button>
              )}
            </div>
          </DialogHeader>

          {/* Two-pane body: Category rail + Scrollable 2-column provider grid */}
          <div className="flex-1 min-h-0 flex flex-col sm:flex-row overflow-hidden">
            <nav
              aria-label={t("ai.providers.modal.categoriesLabel")}
              className="sm:w-[156px] shrink-0 border-b sm:border-b-0 sm:border-r border-border/50 bg-muted/20 p-2.5 flex sm:flex-col gap-1 overflow-x-auto sm:overflow-y-auto"
            >
              {navTabs.map((tab) => {
                const isActive = activeTab === tab;
                const count = tabCounts[tab];
                const isDimmed = isSearching && count === 0;
                const isSponsorTab = tab === "sponsor";

                return (
                  <React.Fragment key={tab}>
                    {tab === "official" && (
                      <div className="hidden sm:block my-1 border-t border-border/50" />
                    )}
                    <button
                      type="button"
                      aria-pressed={isActive}
                      onClick={() => setActiveTab(tab)}
                      className={cn(
                        "flex h-8 shrink-0 sm:shrink items-center justify-between gap-2 rounded-lg px-2.5 text-left text-xs transition-colors",
                        isActive
                          ? "bg-accent text-accent-foreground font-medium shadow-xs"
                          : "text-muted-foreground hover:bg-muted/60 hover:text-foreground",
                        isDimmed && !isActive && "opacity-45",
                      )}
                    >
                      <span className="flex items-center gap-1.5 min-w-0">
                        {isSponsorTab && (
                          <Sparkles
                            size={12}
                            className={cn(
                              "shrink-0",
                              isActive ? "text-amber-500" : "text-amber-500/80",
                            )}
                          />
                        )}
                        <span className="truncate">{t(getCategoryLabelKey(tab))}</span>
                      </span>
                      <span
                        className={cn(
                          "shrink-0 text-[11px] tabular-nums",
                          isActive ? "text-accent-foreground/75" : "text-muted-foreground/70",
                        )}
                      >
                        {count}
                      </span>
                    </button>
                  </React.Fragment>
                );
              })}
            </nav>

            <div className="flex-1 min-h-0 overflow-y-auto p-4">
              {visibleSections.length === 0 ? (
                <div className="flex flex-col items-center justify-center gap-2 py-12 text-center">
                  <p className="text-sm font-medium text-foreground">
                    {t("ai.providers.modal.noResults")}
                  </p>
                  <p className="text-xs text-muted-foreground max-w-[300px]">
                    {t("ai.providers.modal.noResultsHint")}
                  </p>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="mt-2 gap-1.5"
                    onClick={() => handleSelectProvider("custom")}
                  >
                    <Plus size={13} />
                    {t("ai.providers.modal.useCustom")}
                  </Button>
                </div>
              ) : (
                <div className="space-y-4">
                  {visibleSections.map((section) => (
                    <section
                      key={section.category}
                      aria-labelledby={`provider-section-${section.category}`}
                      className="space-y-2"
                    >
                      <div className="flex items-center justify-between gap-2 px-0.5">
                        <h3
                          id={`provider-section-${section.category}`}
                          className="flex items-center gap-1.5 text-xs font-medium text-muted-foreground"
                        >
                          {section.category === "sponsor" && (
                            <Sparkles size={12} className="text-amber-500 shrink-0" />
                          )}
                          <span>{t(getCategoryLabelKey(section.category))}</span>
                        </h3>
                        {section.category === "sponsor" && (
                          <span className="text-[11px] text-muted-foreground/65 truncate">
                            {t("ai.providers.modal.categoryHint.sponsor")}
                          </span>
                        )}
                      </div>

                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                        {section.entries.map((entry) =>
                          entry.isSponsor ? (
                            <SponsorProviderCard
                              key={entry.providerId}
                              entry={entry}
                              displayName={resolveDisplayName(entry)}
                              subtitle={resolveSubtitle(entry)}
                              isConfigured={configuredSet.has(entry.providerId)}
                              onSelect={() => handleSelectProvider(entry.providerId)}
                            />
                          ) : (
                            <PresetProviderCard
                              key={entry.providerId}
                              entry={entry}
                              displayName={resolveDisplayName(entry)}
                              subtitle={resolveSubtitle(entry)}
                              isConfigured={configuredSet.has(entry.providerId)}
                              onSelect={() => handleSelectProvider(entry.providerId)}
                            />
                          ),
                        )}
                      </div>
                    </section>
                  ))}
                </div>
              )}
            </div>
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
};

const AddedCornerRibbon: React.FC<{ label: string }> = ({ label }) => (
  <span
    aria-label={label}
    className="pointer-events-none select-none absolute -right-[24px] top-[7px] z-10 w-[74px] rotate-45 bg-foreground/[0.08] py-[1.5px] text-center text-[9px] font-medium leading-tight tracking-tight text-muted-foreground dark:bg-white/[0.12] dark:text-zinc-300"
  >
    {label}
  </span>
);

interface SponsorProviderCardProps {
  entry: ProviderCatalogEntry;
  displayName: string;
  subtitle: string;
  isConfigured: boolean;
  onSelect: () => void;
}

const SponsorProviderCard: React.FC<SponsorProviderCardProps> = ({
  entry,
  displayName,
  subtitle,
  isConfigured,
  onSelect,
}) => {
  const { t } = useI18n();

  return (
    <div className="group relative flex min-w-0 items-center overflow-hidden rounded-lg border border-primary/25 bg-primary/[0.03] transition-all hover:border-primary/50 hover:bg-primary/[0.06] focus-within:ring-2 focus-within:ring-ring">
      {isConfigured && <AddedCornerRibbon label={t("ai.providers.modal.added")} />}
      <button
        type="button"
        onClick={onSelect}
        className="flex min-w-0 flex-1 items-center gap-2.5 pl-3 pr-1.5 py-2.5 text-left focus-visible:outline-none"
      >
        <ProviderIconBadge providerId={entry.providerId} size="md" />
        <span className="min-w-0 flex-1">
          <span className="flex items-center gap-1.5 min-w-0">
            <span className="truncate text-sm font-medium text-foreground">
              {displayName}
            </span>
            {entry.sponsorBadgeKey && (
              <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-emerald-500/25 bg-emerald-500/10 px-1.5 py-0.5 text-[10px] font-medium leading-none text-emerald-600 dark:text-emerald-400">
                <Gift size={10} className="shrink-0" />
                {t(entry.sponsorBadgeKey)}
              </span>
            )}
          </span>
          {subtitle && (
            <span className="mt-0.5 block truncate text-[11px] text-muted-foreground">
              {subtitle}
            </span>
          )}
        </span>
      </button>

      {entry.sponsorUrl && (
        <Tooltip>
          <TooltipTrigger asChild>
            <a
              href={entry.sponsorUrl}
              target="_blank"
              rel="noopener noreferrer"
              onClick={(e) => {
                e.preventDefault();
                e.stopPropagation();
                openExternalUrl(entry.sponsorUrl!);
              }}
              aria-label={entry.sponsorCtaKey ? t(entry.sponsorCtaKey) : displayName}
              className={cn(
                "mr-2 flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-muted-foreground/70 transition-colors hover:bg-primary/10 hover:text-primary",
                isConfigured && "self-end mb-1.5",
              )}
            >
              <ExternalLink size={12} />
            </a>
          </TooltipTrigger>
          <TooltipContent side="top">
            {entry.sponsorCtaKey ? t(entry.sponsorCtaKey) : displayName}
          </TooltipContent>
        </Tooltip>
      )}
    </div>
  );
};

interface PresetProviderCardProps {
  entry: ProviderCatalogEntry;
  displayName: string;
  subtitle: string;
  isConfigured: boolean;
  onSelect: () => void;
}

const PresetProviderCard: React.FC<PresetProviderCardProps> = ({
  entry,
  displayName,
  subtitle,
  isConfigured,
  onSelect,
}) => {
  const { t } = useI18n();

  return (
    <button
      type="button"
      onClick={onSelect}
      className="group relative flex min-w-0 items-center gap-3 overflow-hidden rounded-lg border border-border/70 bg-card/60 px-3 py-2.5 text-left transition-all hover:border-primary/45 hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      {isConfigured && <AddedCornerRibbon label={t("ai.providers.modal.added")} />}
      <ProviderIconBadge providerId={entry.providerId} size="md" />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium text-foreground">
          {displayName}
        </span>
        {subtitle && (
          <span className="mt-0.5 block truncate text-[11px] text-muted-foreground">
            {subtitle}
          </span>
        )}
      </span>
      <Plus
        size={14}
        className={cn(
          "shrink-0 text-muted-foreground/35 transition-colors group-hover:text-primary",
          isConfigured && "self-end mb-0.5",
        )}
      />
    </button>
  );
};
