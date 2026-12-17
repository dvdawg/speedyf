/** How commands outside the Projects screen reach state that lives inside
 * its components: the list's multi-selection, the graph's view, the new
 * project field, the detail column's lookup results.
 *
 * Two shapes. A registration is a handler a mounted component leaves here
 * and takes back on cleanup, read on demand like `citeSelection`: it exists
 * only while there is something on screen to act on. A request is a signal
 * a component consumes when it is (or next becomes) mounted, so a command
 * can switch to the screen and ask in the same breath. */
import { createSignal } from 'solid-js';

/* ---- registrations ---- */

export interface GraphControls {
  fit: () => void;
  resetLayout: () => void;
  hasMoved: () => boolean;
}

let graph: GraphControls | null = null;
let merge: (() => void) | null = null;

/** Returns the unregister. */
export function registerGraphControls(controls: GraphControls): () => void {
  graph = controls;
  return () => {
    if (graph === controls) graph = null;
  };
}

/** The graph on screen, if one is. */
export function graphControls(): GraphControls | null {
  return graph;
}

/** The list's way into its merge confirmation for the multi-selection.
 * Returns the unregister. */
export function registerMergeRequest(begin: () => void): () => void {
  merge = begin;
  return () => {
    if (merge === begin) merge = null;
  };
}

/** Shows the list's inline merge confirmation. Never merges by itself:
 * false when no list is there to ask. */
export function requestMerge(): boolean {
  if (!merge) return false;
  merge();
  return true;
}

/** The graph's find: how many of what is drawn match the query, which of
 * them is current, and the way between them. The graph leaves it here
 * while mounted; the search field above it reads it. A signal, since the
 * field is drawn before the graph that answers it. */
export interface GraphFind {
  /** Null while the query is blank; `current` is 1-based, 0 for none. */
  status: () => { total: number; current: number } | null;
  /** Pans to the next match (-1: the previous) and selects it. */
  step: (dir: 1 | -1) => void;
  /** Hands the keyboard back to the drawing. */
  focusCanvas: () => void;
}

const [find, setFind] = createSignal<GraphFind | null>(null);
let findNow: GraphFind | null = null;
let findField: (() => void) | null = null;

/** Returns the unregister. */
export function registerGraphFind(controls: GraphFind): () => void {
  findNow = controls;
  setFind(() => controls);
  return () => {
    if (findNow !== controls) return;
    findNow = null;
    setFind(null);
  };
}

/** The graph's find, if a graph is on screen. Reactive. */
export function graphFind(): GraphFind | null {
  return find();
}

/** The middle column's search field, for Cmd+F over the graph. Returns
 * the unregister. */
export function registerFindField(focus: () => void): () => void {
  findField = focus;
  return () => {
    if (findField === focus) findField = null;
  };
}

/** Focuses the search field; false when none is there. */
export function focusFindField(): boolean {
  if (!findField) return false;
  findField();
  return true;
}

/* ---- requests ---- */

const [newProject, setNewProject] = createSignal(false);
const [titleLookup, setTitleLookup] = createSignal<string | null>(null);

/** Asks the left column to open its new-project field. */
export function requestNewProject(): void {
  setNewProject(true);
}

/** Whether a new-project field was asked for; reading it with `take`
 * consumes the request. */
export function newProjectRequested(): boolean {
  return newProject();
}

export function takeNewProjectRequest(): void {
  setNewProject(false);
}

/** Rename or delete a project, asked of the left column: it opens the row's
 * rename field or its delete confirmation, exactly as the row menu does. */
export interface ProjectEditRequest {
  kind: 'rename' | 'delete';
  projectId: string;
}

const [projectEdit, setProjectEdit] = createSignal<ProjectEditRequest | null>(null);

export function requestProjectEdit(request: ProjectEditRequest): void {
  setProjectEdit(request);
}

/** The pending request; reading it with `take` consumes it. */
export function projectEditRequested(): ProjectEditRequest | null {
  return projectEdit();
}

export function takeProjectEditRequest(): void {
  setProjectEdit(null);
}

/** Asks the detail column to search by title for this item, once it shows
 * it, so the matches appear where they can be picked. */
export function requestTitleLookup(paperId: string): void {
  setTitleLookup(paperId);
}

export function titleLookupRequested(): string | null {
  return titleLookup();
}

export function takeTitleLookupRequest(): void {
  setTitleLookup(null);
}

const [details, setDetails] = createSignal(false);

/** Asks a narrow screen to unfold its detail column (where a project's
 * notepad shows), now or when the screen next mounts. A wide one shows it
 * anyway and just consumes the request. */
export function requestDetails(): void {
  setDetails(true);
}

export function detailsRequested(): boolean {
  return details();
}

export function takeDetailsRequest(): void {
  setDetails(false);
}
