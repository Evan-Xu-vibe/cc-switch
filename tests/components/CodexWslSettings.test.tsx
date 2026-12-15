import { useState } from "react";
import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SettingsFormState } from "@/hooks/useSettings";
import { CodexWslSettings } from "@/components/settings/CodexWslSettings";
import { codexWslApi } from "@/lib/api/codexWsl";
import { renderWithQueryClient } from "../utils/testQueryClient";

vi.mock("@/lib/api/codexWsl", () => ({
  codexWslApi: {
    distributions: vi.fn(),
    resolveConfigDir: vi.fn(),
    sync: vi.fn(),
  },
}));
const target = {
  distribution: "Ubuntu",
  configDir: "/home/test/.codex",
  proxyHost: "",
};
const save = vi.fn();
function Harness({
  initial = null,
  isSaving = false,
}: {
  initial?: SettingsFormState["codexWslSync"];
  isSaving?: boolean;
}) {
  const [settings, setSettings] = useState({
    codexWslSync: initial,
  } as SettingsFormState);
  return (
    <CodexWslSettings
      settings={settings}
      isSaving={isSaving}
      onAutoSave={async (updates) => {
        const result = await save(updates);
        if (result) setSettings((current) => ({ ...current, ...updates }));
        return result;
      }}
    />
  );
}
async function select(name: string) {
  await waitFor(() => expect(screen.getByRole("combobox")).toBeEnabled());
  const user = userEvent.setup();
  await user.click(screen.getByRole("combobox"));
  await user.click(await screen.findByRole("option", { name }));
}

describe("Codex WSL synchronization", () => {
  beforeEach(() => {
    HTMLElement.prototype.scrollIntoView = vi.fn();
    save.mockReset().mockResolvedValue(true);
    vi.mocked(codexWslApi.distributions)
      .mockReset()
      .mockResolvedValue(["Ubuntu", "Debian"]);
    vi.mocked(codexWslApi.resolveConfigDir)
      .mockReset()
      .mockResolvedValue(target.configDir);
    vi.mocked(codexWslApi.sync).mockReset().mockResolvedValue(undefined);
  });
  it("is off by default and discovers distributions without changing settings", async () => {
    renderWithQueryClient(<Harness />);
    await waitFor(() =>
      expect(codexWslApi.distributions).toHaveBeenCalledOnce(),
    );
    expect(screen.getByRole("combobox")).toHaveTextContent(
      "settings.codexWsl.disabled",
    );
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(save).not.toHaveBeenCalled();
  });
  it("resolves the selected Linux home and saves one distribution", async () => {
    renderWithQueryClient(<Harness />);
    await select("Ubuntu");
    await waitFor(() =>
      expect(save).toHaveBeenCalledWith({ codexWslSync: target }),
    );
    expect(codexWslApi.resolveConfigDir).toHaveBeenCalledWith("Ubuntu");
    expect(
      await screen.findByRole("textbox", {
        name: "settings.codexWsl.configDir",
      }),
    ).toHaveValue(target.configDir);
  });
  it("keeps the saved target when enabling fails", async () => {
    save.mockResolvedValue(false);
    renderWithQueryClient(<Harness />);
    await select("Ubuntu");
    await waitFor(() => expect(save).toHaveBeenCalledOnce());
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("combobox")).toHaveTextContent(
      "settings.codexWsl.disabled",
    );
  });
  it("disables without querying the distribution home", async () => {
    renderWithQueryClient(<Harness initial={target} />);
    await select("settings.codexWsl.disabled");
    await waitFor(() =>
      expect(save).toHaveBeenCalledWith({ codexWslSync: null }),
    );
    expect(codexWslApi.resolveConfigDir).not.toHaveBeenCalled();
  });
  it("saves a custom CODEX_HOME and a Windows host for NAT", async () => {
    renderWithQueryClient(<Harness initial={target} />);
    fireEvent.change(
      screen.getByRole("textbox", { name: "settings.codexWsl.configDir" }),
      {
        target: { value: " /opt/codex/ " },
      },
    );
    fireEvent.change(
      screen.getByRole("textbox", { name: "settings.codexWsl.proxyHost" }),
      {
        target: { value: " 172.30.16.1 " },
      },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "settings.codexWsl.save" }),
    );
    await waitFor(() =>
      expect(save).toHaveBeenCalledWith({
        codexWslSync: {
          ...target,
          configDir: "/opt/codex",
          proxyHost: "172.30.16.1",
        },
      }),
    );
    expect(codexWslApi.sync).not.toHaveBeenCalled();
    expect(await screen.findByRole("status")).toHaveTextContent(
      "settings.codexWsl.synced",
    );
  });
  it("can sync unchanged settings immediately", async () => {
    renderWithQueryClient(<Harness initial={target} />);
    fireEvent.click(
      screen.getByRole("button", { name: "settings.codexWsl.sync" }),
    );
    await waitFor(() => expect(codexWslApi.sync).toHaveBeenCalledOnce());
    expect(save).not.toHaveBeenCalled();
    expect(await screen.findByRole("status")).toBeInTheDocument();
  });
  it("shows errors and retains an unavailable saved distribution", async () => {
    vi.mocked(codexWslApi.distributions).mockRejectedValue(
      new Error("WSL unavailable"),
    );
    renderWithQueryClient(<Harness initial={target} />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "WSL unavailable",
    );
    expect(screen.getByRole("combobox")).toHaveTextContent("Ubuntu");
    vi.mocked(codexWslApi.distributions).mockResolvedValue(["Ubuntu"]);
    fireEvent.click(
      screen.getByRole("button", { name: "settings.codexWsl.refresh" }),
    );
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });
  it("does not save when resolving the Linux home fails", async () => {
    vi.mocked(codexWslApi.resolveConfigDir).mockRejectedValue(
      new Error("distribution stopped"),
    );
    renderWithQueryClient(<Harness />);
    await select("Ubuntu");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "distribution stopped",
    );
    expect(save).not.toHaveBeenCalled();
  });
  it("shows an empty state and permits refreshing", async () => {
    vi.mocked(codexWslApi.distributions).mockResolvedValue([]);
    renderWithQueryClient(<Harness />);
    expect(
      await screen.findByText("settings.codexWsl.empty"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "settings.codexWsl.refresh" }),
    ).toBeEnabled();
  });
  it("reports synchronization failures without displaying success", async () => {
    vi.mocked(codexWslApi.sync).mockRejectedValue(
      new Error("permission denied"),
    );
    renderWithQueryClient(<Harness initial={target} />);
    fireEvent.click(
      screen.getByRole("button", { name: "settings.codexWsl.sync" }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "permission denied",
    );
    expect(screen.queryByRole("status")).toBeNull();
  });
  it("disables controls during settings persistence", async () => {
    renderWithQueryClient(<Harness initial={target} isSaving />);
    expect(screen.getByRole("combobox")).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "settings.codexWsl.sync" }),
    ).toBeDisabled();
    expect(
      screen.getByRole("textbox", { name: "settings.codexWsl.configDir" }),
    ).toBeDisabled();
  });
});
