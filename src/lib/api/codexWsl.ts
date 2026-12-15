import { invoke } from "@tauri-apps/api/core";

export const codexWslApi = {
  distributions: () => invoke<string[]>("list_codex_wsl_distributions"),
  resolveConfigDir: (distribution: string) =>
    invoke<string>("resolve_codex_wsl_config_dir", { distribution }),
  sync: () => invoke<void>("sync_codex_wsl"),
};
