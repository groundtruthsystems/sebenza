/**
 * Every call a worktree pane makes, bound to one project's base (`/<prefix>`).
 *
 * The dashboard's module-level `api` is fixed to the project in the URL; a
 * solution workspace shows worktrees from several projects, so it builds one
 * of these per project instead (application-architecture.md, WorktreePane).
 */

import { createApi } from "./api-contract";
import { mapWorktree } from "./api";
import type { TracksClient } from "./TracksBoard";
import type { WorktreeInfo } from "./types";

export interface ProjectClient extends TracksClient {
  /** `/<prefix>`: the base every call and socket of this project uses. */
  base: string;
  fetchWorktrees(): Promise<WorktreeInfo[]>;
  openWorktree(branch: string): Promise<void>;
  createTab(branch: string): Promise<void>;
  createShellTab(branch: string): Promise<void>;
  createAgentTab(branch: string, agentId: string): Promise<void>;
  selectTab(branch: string, tabId: string): Promise<void>;
  deleteTab(branch: string, tabId: string): Promise<void>;
}

const clients = new Map<string, ProjectClient>();

/** The client for `base`, one per project so pane effects stay stable. */
export function createProjectClient(base: string): ProjectClient {
  const cached = clients.get(base);
  if (cached) return cached;
  const api = createApi(base);
  const client: ProjectClient = {
    base,
    async fetchWorktrees() {
      const res = await api.fetchWorktrees();
      return res.worktrees.map((w) => mapWorktree(w));
    },
    async openWorktree(branch) {
      await api.openWorktree({ params: { name: branch }, body: {} });
    },
    async createTab(branch) {
      await api.createWorktreeTab({ params: { name: branch }, body: {} });
    },
    async createShellTab(branch) {
      await api.createWorktreeShellTab({ params: { name: branch } });
    },
    async createAgentTab(branch, agentId) {
      await api.createWorktreeAgentTab({ params: { name: branch }, body: { agent: agentId } });
    },
    async selectTab(branch, tabId) {
      await api.selectWorktreeTab({ params: { name: branch, tabId } });
    },
    async deleteTab(branch, tabId) {
      await api.deleteWorktreeTab({ params: { name: branch, tabId } });
    },
    fetchTracks: (branch) => api.fetchTracks({ params: { name: branch } }),
    fetchTrackFile: (branch, path) =>
      api.fetchTrackFile({ params: { name: branch }, query: { path } }),
    saveTrackFile: (branch, path, expectedHash, content) =>
      api.saveTrackFile({ params: { name: branch }, body: { path, expectedHash, content } }),
  };
  clients.set(base, client);
  return client;
}
