import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { RefreshCw } from "lucide-react";
import type { SettingsFormState } from "@/hooks/useSettings";
import { codexWslApi } from "@/lib/api/codexWsl";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { SettingsRow } from "./SettingsLayout";

const OFF = "__disabled__";

export function CodexWslSettings({
  settings,
  isSaving,
  onAutoSave,
}: {
  settings: SettingsFormState;
  isSaving: boolean;
  onAutoSave: (updates: Partial<SettingsFormState>) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const target = settings.codexWslSync;
  const [distributions, setDistributions] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [configDir, setConfigDir] = useState(target?.configDir ?? "");
  const [proxyHost, setProxyHost] = useState(target?.proxyHost ?? "");
  const [synced, setSynced] = useState(false);

  useEffect(() => {
    setConfigDir(target?.configDir ?? "");
    setProxyHost(target?.proxyHost ?? "");
    setSynced(false);
  }, [target?.distribution, target?.configDir, target?.proxyHost]);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setDistributions(await codexWslApi.distributions());
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const selectDistribution = async (distribution: string) => {
    setBusy(true);
    setSynced(false);
    setError("");
    try {
      const next =
        distribution === OFF
          ? null
          : {
              distribution,
              configDir: await codexWslApi.resolveConfigDir(distribution),
              proxyHost: "",
            };
      await onAutoSave({ codexWslSync: next });
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const dirty =
    !!target &&
    (configDir.trim() !== target.configDir ||
      proxyHost.trim() !== target.proxyHost);
  const apply = async () => {
    if (!target) return;
    setBusy(true);
    setSynced(false);
    setError("");
    try {
      if (dirty) {
        const saved = await onAutoSave({
          codexWslSync: {
            ...target,
            configDir: configDir.trim().replace(/\/+$/, ""),
            proxyHost: proxyHost.trim(),
          },
        });
        setSynced(saved);
      } else {
        await codexWslApi.sync();
        setSynced(true);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const names = [
    ...new Set([...distributions, ...(target ? [target.distribution] : [])]),
  ];
  const disabled = busy || isSaving;
  return (
    <>
      <SettingsRow
        label={t("settings.codexWsl.title")}
        help={{
          title: t("settings.codexWsl.title"),
          body: t("settings.codexWsl.help"),
        }}
        description={
          !loading && !names.length ? t("settings.codexWsl.empty") : undefined
        }
        control={
          <>
            <Select
              value={target?.distribution ?? OFF}
              onValueChange={(value) => void selectDistribution(value)}
              disabled={disabled || loading}
            >
              <SelectTrigger
                aria-label={t("settings.codexWsl.distribution")}
                className="w-44"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={OFF}>
                  {t("settings.codexWsl.disabled")}
                </SelectItem>
                {names.map((name) => (
                  <SelectItem key={name} value={name}>
                    {name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <Button
              variant="ghost"
              size="icon"
              disabled={disabled || loading}
              onClick={() => void load()}
              aria-label={t("settings.codexWsl.refresh")}
            >
              <RefreshCw
                className={loading ? "h-4 w-4 animate-spin" : "h-4 w-4"}
              />
            </Button>
          </>
        }
      >
        {error && (
          <div
            role="alert"
            className="break-all text-caption text-status-error"
          >
            {error}
          </div>
        )}
        {synced && (
          <div role="status" className="text-caption text-fg-2">
            {t("settings.codexWsl.synced")}
          </div>
        )}
      </SettingsRow>
      {target && (
        <>
          <SettingsRow
            label={t("settings.codexWsl.configDir")}
            htmlFor="codex-wsl-config-dir"
            help={{
              title: t("settings.codexWsl.configDir"),
              body: t("settings.codexWsl.configDirHelp"),
            }}
          >
            <Input
              id="codex-wsl-config-dir"
              value={configDir}
              disabled={disabled}
              onChange={(event) => {
                setConfigDir(event.target.value);
                setSynced(false);
              }}
            />
          </SettingsRow>
          <SettingsRow
            label={t("settings.codexWsl.proxyHost")}
            htmlFor="codex-wsl-proxy-host"
            help={{
              title: t("settings.codexWsl.proxyHost"),
              body: t("settings.codexWsl.proxyHostHelp"),
            }}
          >
            <div className="flex gap-2">
              <Input
                id="codex-wsl-proxy-host"
                value={proxyHost}
                placeholder="127.0.0.1"
                disabled={disabled}
                onChange={(event) => {
                  setProxyHost(event.target.value);
                  setSynced(false);
                }}
              />
              <Button
                variant="solid"
                size="compact"
                disabled={disabled || !configDir.trim()}
                onClick={() => void apply()}
              >
                {dirty
                  ? t("settings.codexWsl.save")
                  : t("settings.codexWsl.sync")}
              </Button>
            </div>
          </SettingsRow>
        </>
      )}
    </>
  );
}
