/** Filing the open PDF where it is: a file outside every library folder
 * (slides beside their .tex, say) joins the library as itself, without a
 * copy and without its folder, so a rebuilt file stays the same item. The
 * palette's Add to Project rows for such a file, and the Paper panel's
 * Keep in place, take this path; drops on a project still copy
 * (fileDrop.ts). */
import { engine } from '../../lib/transport/engine';
import { flashStatus } from '../../stores/statusMessage';
import type { Paper, Project } from '../../types/engine';
import { refreshActivePaper } from './activePaper';
import { projectsStore } from './projectsStore';

const baseName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** Keep `path` in the library where it is, and in `project` when given.
 * Undefined when the engine refused; the error is on the store. */
export async function keepInPlace(path: string, project?: Project): Promise<Paper | undefined> {
  let paper: Paper;
  try {
    paper = await engine.libraryAddFile(path);
  } catch (error) {
    projectsStore.reportError(error);
    return undefined;
  }
  if (project) {
    await projectsStore.setMembership(paper.id, project.id, true);
    flashStatus(`Added ${baseName(path)} to ${project.name}`);
  }
  void refreshActivePaper();
  return paper;
}
