export interface ProjectDeletionActions {
  closeProject: () => Promise<boolean>;
  deleteProjects: (projectIds: readonly string[]) => Promise<void>;
  reloadProjects: () => Promise<unknown>;
}

export async function deleteProjectAfterClosingActive(
  projectId: string,
  activeProjectId: string | null,
  actions: ProjectDeletionActions,
): Promise<boolean> {
  if (projectId === activeProjectId && !(await actions.closeProject())) {
    return false;
  }
  return deleteAndRefresh([projectId], actions);
}

export async function clearProjectsAfterClosingActive(
  projectIds: readonly string[],
  activeProjectId: string | null,
  actions: ProjectDeletionActions,
): Promise<boolean> {
  if (activeProjectId && !(await actions.closeProject())) return false;
  return deleteAndRefresh(projectIds, actions);
}

async function deleteAndRefresh(ids: readonly string[], actions: ProjectDeletionActions) {
  try {
    await actions.deleteProjects(ids);
    return true;
  } finally {
    await actions.reloadProjects();
  }
}
