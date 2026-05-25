import { invoke } from "@tauri-apps/api/core";
import {
  DndContext,
  DragEndEvent,
  DragOverlay,
  DragOverEvent,
  DragStartEvent,
  PointerSensor,
  closestCorners,
  useDroppable,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { ClipboardList, GripVertical, Plus, RefreshCcw, Search, Trash2, X } from "lucide-react";
import { FormEvent, useCallback, useEffect, useMemo, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  Background,
  Handle,
  MarkerType,
  Panel,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import dagre from "@dagrejs/dagre";

type Status = "todo" | "doing" | "done";

type Card = {
  id: string;
  title: string;
  description: string | null;
  status: Status;
  position: number;
  depends_on_ids: string[];
  blocked_by_ids: string[];
  created_at: string;
  updated_at: string;
};

type Draft = {
  title: string;
  description: string;
};

const columns: Array<{ status: Status; title: string }> = [
  { status: "todo", title: "Todo" },
  { status: "doing", title: "Doing" },
  { status: "done", title: "Done" },
];

const emptyDraft: Draft = { title: "", description: "" };

export default function App() {
  const [cards, setCards] = useState<Card[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [dragStartCards, setDragStartCards] = useState<Card[] | null>(null);
  const [descriptionMode, setDescriptionMode] = useState<"edit" | "preview">("edit");
  const [drafts, setDrafts] = useState<Record<Status, Draft>>({
    todo: emptyDraft,
    doing: emptyDraft,
    done: emptyDraft,
  });
  const [editing, setEditing] = useState<Card | null>(null);
  const [modalView, setModalView] = useState<"detail" | "graph">("detail");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [searchQuery, setSearchQuery] = useState("");
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 8 } }));

  const visibleCards = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return cards;
    return cards.filter((card) => matchesSearch(card, query));
  }, [cards, searchQuery]);
  const grouped = useMemo(() => groupCards(visibleCards), [visibleCards]);
  const activeCard = activeId ? cards.find((card) => card.id === activeId) ?? null : null;
  const matchCount = searchQuery.trim() ? visibleCards.length : null;

  const refresh = useCallback(async ({ showLoading = false }: { showLoading?: boolean } = {}) => {
    if (showLoading) setLoading(true);
    setError(null);
    try {
      setCards(await invoke<Card[]>("list_cards"));
    } catch (cause) {
      setError(String(cause));
    } finally {
      if (showLoading) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh({ showLoading: true });
  }, [refresh]);

  useEffect(() => {
    if (editing || activeId) return;

    const timer = window.setInterval(() => {
      void refresh();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [activeId, editing, refresh]);

  useEffect(() => {
    document.body.classList.toggle("modal-open", Boolean(editing));
    return () => {
      document.body.classList.remove("modal-open");
    };
  }, [editing]);

  useEffect(() => {
    if (!editing) setModalView("detail");
  }, [editing]);

  async function createCard(status: Status, event: FormEvent) {
    event.preventDefault();
    const draft = drafts[status];
    if (!draft.title.trim()) return;

    setError(null);
    try {
      await invoke<Card>("create_card", {
        title: draft.title,
        description: draft.description.trim() || null,
        status,
      });
      setDrafts((current) => ({ ...current, [status]: emptyDraft }));
      await refresh();
    } catch (cause) {
      setError(String(cause));
    }
  }

  async function updateCard(event: FormEvent) {
    event.preventDefault();
    if (!editing) return;

    setError(null);
    try {
      const updated = await invoke<Card>("update_card", {
        id: editing.id,
        title: editing.title,
        description: editing.description?.trim() || null,
        status: editing.status,
      });
      if (!sameIds(updated.depends_on_ids, editing.depends_on_ids)) {
        await invoke<Card>("set_card_dependencies", {
          id: editing.id,
          dependsOnIds: editing.depends_on_ids,
        });
      }
      setEditing(null);
      await refresh();
    } catch (cause) {
      setError(String(cause));
    }
  }

  function toggleDependency(dependsOnId: string) {
    if (!editing) return;
    const selected = editing.depends_on_ids.includes(dependsOnId);
    setEditing({
      ...editing,
      depends_on_ids: selected
        ? editing.depends_on_ids.filter((id) => id !== dependsOnId)
        : [...editing.depends_on_ids, dependsOnId],
    });
  }

  async function deleteCard(id: string) {
    setError(null);
    try {
      await invoke("delete_card", { id });
      setEditing(null);
      await refresh();
    } catch (cause) {
      setError(String(cause));
    }
  }

  async function copyDailyMarkdown() {
    const markdown = buildDailyMarkdown(cards);
    try {
      await navigator.clipboard.writeText(markdown);
    } catch (cause) {
      setError(String(cause));
    }
  }

  function handleDragStart(event: DragStartEvent) {
    setActiveId(String(event.active.id));
    setDragStartCards(cards);
  }

  function handleDragOver(event: DragOverEvent) {
    const id = String(event.active.id);
    const overId = event.over ? String(event.over.id) : null;
    if (!overId) return;

    setCards((current) => moveByDropTarget(current, id, overId) ?? current);
  }

  async function handleDragEnd(event: DragEndEvent) {
    const id = String(event.active.id);
    const initialCard = dragStartCards?.find((card) => card.id === id);
    const nextCards = event.over ? moveByDropTarget(cards, id, String(event.over.id)) ?? cards : dragStartCards;
    const movedCard = nextCards?.find((card) => card.id === id);

    setActiveId(null);
    setDragStartCards(null);

    if (!event.over) {
      if (dragStartCards) setCards(dragStartCards);
      return;
    }

    if (!initialCard || !movedCard || !nextCards) return;

    setCards(nextCards);
    if (initialCard.status === movedCard.status && initialCard.position === movedCard.position) return;

    try {
      await invoke<Card>("move_card", {
        id,
        status: movedCard.status,
        position: movedCard.position,
      });
      await refresh();
    } catch (cause) {
      setError(String(cause));
      await refresh();
    }
  }

  return (
    <main className="app-shell">
      <header className="topbar">
        <div>
          <h1>Mitorero</h1>
          <p>Local Kanban</p>
        </div>
        <div className="topbar-actions">
          <div className="search-field">
            <Search size={15} aria-hidden />
            <input
              type="search"
              value={searchQuery}
              placeholder="Search id / title / description"
              onChange={(event) => setSearchQuery(event.target.value)}
              aria-label="Search cards"
            />
            {searchQuery ? (
              <button
                className="search-clear"
                type="button"
                onClick={() => setSearchQuery("")}
                aria-label="Clear search"
              >
                <X size={14} />
              </button>
            ) : null}
          </div>
          <button className="toolbar-button" type="button" onClick={copyDailyMarkdown}>
            <ClipboardList size={17} />
            Copy Todo/Doing
          </button>
          <button className="icon-button" type="button" onClick={() => void refresh()} aria-label="Refresh">
            <RefreshCcw size={18} />
          </button>
        </div>
      </header>

      {error ? (
        <div className="error-banner">
          <span>{error}</span>
          <button type="button" onClick={() => setError(null)} aria-label="Dismiss">
            <X size={16} />
          </button>
        </div>
      ) : null}

      {matchCount !== null ? (
        <div className="search-summary" role="status">
          {matchCount === 0
            ? `No cards match "${searchQuery.trim()}"`
            : `${matchCount} card${matchCount === 1 ? "" : "s"} match "${searchQuery.trim()}"`}
        </div>
      ) : null}

      <DndContext
        sensors={sensors}
        collisionDetection={closestCorners}
        onDragStart={handleDragStart}
        onDragOver={handleDragOver}
        onDragEnd={handleDragEnd}
      >
        <section className="board" aria-busy={loading}>
          {columns.map((column) => (
            <Column
              key={column.status}
              status={column.status}
              title={column.title}
              cards={grouped[column.status]}
              draft={drafts[column.status]}
              onDraftChange={(draft) => setDrafts((current) => ({ ...current, [column.status]: draft }))}
              onCreate={(event) => createCard(column.status, event)}
              onEdit={setEditing}
            />
          ))}
        </section>
        <DragOverlay>{activeCard ? <CardView card={activeCard} dragging onEdit={() => undefined} /> : null}</DragOverlay>
      </DndContext>

      {editing ? (
        <div className="modal-backdrop" role="presentation" onMouseDown={() => setEditing(null)}>
          <form
            className={modalView === "graph" ? "modal graph-mode" : "modal detail-mode"}
            onSubmit={updateCard}
            onMouseDown={(event) => event.stopPropagation()}
          >
            <div className="modal-header">
              <div className="modal-tabs" role="tablist" aria-label="Modal view">
                <button
                  className={modalView === "detail" ? "modal-tab selected" : "modal-tab"}
                  type="button"
                  role="tab"
                  aria-selected={modalView === "detail"}
                  onClick={() => setModalView("detail")}
                >
                  Detail
                </button>
                <button
                  className={modalView === "graph" ? "modal-tab selected" : "modal-tab"}
                  type="button"
                  role="tab"
                  aria-selected={modalView === "graph"}
                  onClick={() => setModalView("graph")}
                >
                  Graph
                </button>
              </div>
              <button className="icon-button" type="button" onClick={() => setEditing(null)} aria-label="Close">
                <X size={18} />
              </button>
            </div>
            {modalView === "detail" ? (
              <div className="modal-body detail-view">
                <label className="field">
                  <span>ID</span>
                  <input value={editing.id} readOnly />
                </label>
                <label className="field">
                  <span>Title</span>
                  <input
                    value={editing.title}
                    onChange={(event) => setEditing({ ...editing, title: event.target.value })}
                    autoFocus
                  />
                </label>
                <div className="field dependencies-field">
                  <span>Depends on</span>
                  <div className="dependency-list">
                    {cards.filter((card) => card.id !== editing.id).length ? (
                      cards
                        .filter((card) => card.id !== editing.id)
                        .map((card) => {
                          const checked = editing.depends_on_ids.includes(card.id);
                          return (
                            <label key={card.id} className="dependency-option">
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleDependency(card.id)}
                              />
                              <span>
                                <button
                                  className="dependency-open"
                                  type="button"
                                  onClick={(event) => {
                                    event.preventDefault();
                                    setEditing(card);
                                  }}
                                >
                                  {card.title}
                                </button>
                                <small>{card.status} · {card.id}</small>
                              </span>
                            </label>
                          );
                        })
                    ) : (
                      <p>No other cards</p>
                    )}
                  </div>
                </div>
                <div className="field description-field">
                  <div className="description-header">
                    <span>Description <em>Markdown</em></span>
                    <div className="description-toggle" role="tablist" aria-label="Description mode">
                      <button
                        className={descriptionMode === "edit" ? "selected" : ""}
                        type="button"
                        role="tab"
                        aria-selected={descriptionMode === "edit"}
                        onClick={() => setDescriptionMode("edit")}
                      >
                        Edit
                      </button>
                      <button
                        className={descriptionMode === "preview" ? "selected" : ""}
                        type="button"
                        role="tab"
                        aria-selected={descriptionMode === "preview"}
                        onClick={() => setDescriptionMode("preview")}
                      >
                        Preview
                      </button>
                    </div>
                  </div>
                  <div className={descriptionMode === "preview" ? "markdown-workspace previewing" : "markdown-workspace"}>
                    <label className="markdown-editor">
                      <span>Edit</span>
                      <textarea
                        value={editing.description ?? ""}
                        onChange={(event) => setEditing({ ...editing, description: event.target.value })}
                        spellCheck={false}
                      />
                    </label>
                    <section className="markdown-preview-pane" aria-label="Markdown preview">
                      <span>Preview</span>
                      <div className="markdown-preview">
                        {editing.description?.trim() ? (
                          <ReactMarkdown remarkPlugins={[remarkGfm]}>{editing.description}</ReactMarkdown>
                        ) : (
                          <p className="preview-empty">No description</p>
                        )}
                      </div>
                    </section>
                  </div>
                </div>
                <div className="field">
                  <span>Status</span>
                  <div className="status-options" role="radiogroup" aria-label="Status">
                    {columns.map((column) => (
                      <button
                        key={column.status}
                        className={editing.status === column.status ? "status-option selected" : "status-option"}
                        type="button"
                        role="radio"
                        aria-checked={editing.status === column.status}
                        onClick={() => setEditing({ ...editing, status: column.status })}
                      >
                        {column.title}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            ) : (
              <div className="modal-body graph-view">
                <DependencyTree
                  cards={cards}
                  focusedId={editing.id}
                  onSelect={(card) => setEditing(card)}
                />
              </div>
            )}
            <div className="modal-actions">
              <button className="danger-button" type="button" onClick={() => deleteCard(editing.id)}>
                <Trash2 size={16} />
                Delete
              </button>
              <button className="primary-button" type="submit">
                Save
              </button>
            </div>
          </form>
        </div>
      ) : null}
    </main>
  );
}

function Column({
  status,
  title,
  cards,
  draft,
  onDraftChange,
  onCreate,
  onEdit,
}: {
  status: Status;
  title: string;
  cards: Card[];
  draft: Draft;
  onDraftChange: (draft: Draft) => void;
  onCreate: (event: FormEvent) => void;
  onEdit: (card: Card) => void;
}) {
  const { setNodeRef } = useDroppable({ id: `column:${status}` });

  return (
    <div className="column" ref={setNodeRef}>
      <div className="column-header">
        <h2>{title}</h2>
        <span>{cards.length}</span>
      </div>
      <SortableContext items={cards.map((card) => card.id)} strategy={verticalListSortingStrategy}>
        <div className="card-list">
          {cards.map((card) => (
            <SortableCard key={card.id} card={card} onEdit={onEdit} />
          ))}
        </div>
      </SortableContext>
      <form className="new-card" onSubmit={onCreate}>
        <input
          value={draft.title}
          placeholder="New card"
          onChange={(event) => onDraftChange({ ...draft, title: event.target.value })}
        />
        <textarea
          value={draft.description}
          placeholder="Notes"
          rows={2}
          onChange={(event) => onDraftChange({ ...draft, description: event.target.value })}
        />
        <button className="add-button" type="submit">
          <Plus size={16} />
          Add
        </button>
      </form>
    </div>
  );
}

function SortableCard({ card, onEdit }: { card: Card; onEdit: (card: Card) => void }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({ id: card.id });
  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  };

  return (
    <div ref={setNodeRef} style={style} className={isDragging ? "card dragging" : "card"}>
      <button className="drag-handle" type="button" aria-label="Drag card" {...attributes} {...listeners}>
        <GripVertical size={16} />
      </button>
      <CardView card={card} onEdit={onEdit} />
    </div>
  );
}

function CardView({
  card,
  dragging = false,
  onEdit,
}: {
  card: Card;
  dragging?: boolean;
  onEdit: (card: Card) => void;
}) {
  return (
    <article
      className={dragging ? "card-content overlay" : "card-content"}
      onClick={() => {
        if (!dragging) onEdit(card);
      }}
    >
      <div>
        <h3>{card.title}</h3>
        {card.depends_on_ids.length ? (
          <div className="card-meta">Depends on {card.depends_on_ids.length}</div>
        ) : null}
        {card.blocked_by_ids.length ? (
          <div className="card-meta">Blocks {card.blocked_by_ids.length}</div>
        ) : null}
        {card.description ? <p className="card-description">{card.description}</p> : null}
      </div>
    </article>
  );
}

function matchesSearch(card: Card, query: string): boolean {
  if (!query) return true;
  if (card.id.toLowerCase().startsWith(query)) return true;
  if (card.title.toLowerCase().includes(query)) return true;
  if (card.description?.toLowerCase().includes(query)) return true;
  return false;
}

function sameIds(left: string[], right: string[]) {
  if (left.length !== right.length) return false;
  const rightIds = new Set(right);
  return left.every((id) => rightIds.has(id));
}

function buildDailyMarkdown(cards: Card[]) {
  const cardById = new Map(cards.map((card) => [card.id, card]));
  const included = new Set(
    cards.filter((card) => card.status === "todo" || card.status === "doing").map((card) => card.id),
  );
  const lines: string[] = [];

  for (const column of columns.filter((column) => column.status !== "done")) {
    const columnCards = cards
      .filter((card) => card.status === column.status)
      .sort(byPosition);
    if (!columnCards.length) continue;

    lines.push(`## ${column.title}`);
    for (const card of columnCards) {
      appendCardLine(lines, card, cardById, included, 0, new Set());
    }
    lines.push("");
  }

  return lines.join("\n").trimEnd() + "\n";
}

function appendCardLine(
  lines: string[],
  card: Card,
  cardById: Map<string, Card>,
  included: Set<string>,
  depth: number,
  seen: Set<string>,
) {
  const indent = "  ".repeat(depth);
  lines.push(`${indent}- ${card.title}`);

  if (seen.has(card.id)) return;
  const nextSeen = new Set(seen);
  nextSeen.add(card.id);

  for (const dependencyId of card.depends_on_ids) {
    if (!included.has(dependencyId)) continue;
    const dependency = cardById.get(dependencyId);
    if (dependency) {
      appendCardLine(lines, dependency, cardById, included, depth + 1, nextSeen);
    }
  }
}

function groupCards(cards: Card[]): Record<Status, Card[]> {
  return {
    todo: cards.filter((card) => card.status === "todo").sort(byPosition),
    doing: cards.filter((card) => card.status === "doing").sort(byPosition),
    done: cards.filter((card) => card.status === "done").sort(byPosition),
  };
}

function byPosition(left: Card, right: Card) {
  return left.position - right.position || left.created_at.localeCompare(right.created_at);
}

function resolveDropTarget(
  overId: string,
  grouped: Record<Status, Card[]>,
): { status: Status; cardId: string | null } | null {
  if (overId.startsWith("column:")) {
    return { status: overId.replace("column:", "") as Status, cardId: null };
  }

  for (const column of columns) {
    if (grouped[column.status].some((card) => card.id === overId)) {
      return { status: column.status, cardId: overId };
    }
  }
  return null;
}

function moveByDropTarget(cards: Card[], cardId: string, overId: string): Card[] | null {
  if (cardId === overId) return null;

  const grouped = groupCards(cards);
  const active = cards.find((card) => card.id === cardId);
  const target = resolveDropTarget(overId, grouped);
  if (!active || !target) return null;

  const sourceCards = grouped[active.status];
  const targetCards = grouped[target.status].filter((card) => card.id !== active.id);
  const sourceIndex = sourceCards.findIndex((card) => card.id === active.id);
  const targetIndex =
    target.cardId === null
      ? targetCards.length
      : targetCards.findIndex((card) => card.id === target.cardId);
  const position = targetIndex < 0 ? targetCards.length : targetIndex;

  if (active.status === target.status && sourceIndex === position) return null;
  return optimisticMove(cards, active.id, target.status, position);
}

const NODE_WIDTH = 200;
const NODE_HEIGHT = 60;

type CardNodeData = { title: string; status: Status; focused: boolean };

function CardNode({ data }: NodeProps<Node<CardNodeData>>) {
  const classes = ["rf-card-node", `status-${data.status}`];
  if (data.focused) classes.push("focused");
  return (
    <div className={classes.join(" ")}>
      <Handle type="target" position={Position.Top} isConnectable={false} />
      <div className="rf-card-node-title">{data.title}</div>
      <Handle type="source" position={Position.Bottom} isConnectable={false} />
    </div>
  );
}

const nodeTypes = { card: CardNode };

function layoutDependencyGraph(nodes: Node<CardNodeData>[], edges: Edge[]) {
  const g = new dagre.graphlib.Graph().setDefaultEdgeLabel(() => ({}));
  g.setGraph({ rankdir: "TB", nodesep: 40, ranksep: 70 });
  nodes.forEach((node) => g.setNode(node.id, { width: NODE_WIDTH, height: NODE_HEIGHT }));
  edges.forEach((edge) => g.setEdge(edge.source, edge.target));
  dagre.layout(g);

  return {
    nodes: nodes.map((node) => {
      const pos = g.node(node.id);
      return {
        ...node,
        targetPosition: Position.Top,
        sourcePosition: Position.Bottom,
        position: { x: pos.x - NODE_WIDTH / 2, y: pos.y - NODE_HEIGHT / 2 },
      };
    }),
    edges,
  };
}

function DependencyTree({
  cards,
  focusedId,
  onSelect,
}: {
  cards: Card[];
  focusedId: string;
  onSelect: (card: Card) => void;
}) {
  const cardById = useMemo(() => new Map(cards.map((card) => [card.id, card])), [cards]);

  const component = useMemo(() => {
    const visited = new Set<string>();
    const queue: string[] = [focusedId];
    while (queue.length) {
      const id = queue.shift()!;
      if (visited.has(id)) continue;
      visited.add(id);
      const card = cardById.get(id);
      if (!card) continue;
      for (const next of card.depends_on_ids) queue.push(next);
      for (const next of card.blocked_by_ids) queue.push(next);
    }
    return visited;
  }, [focusedId, cardById]);

  const layouted = useMemo(() => {
    if (component.size <= 1) return { nodes: [], edges: [] };

    const rawNodes: Node<CardNodeData>[] = Array.from(component)
      .map((id) => cardById.get(id))
      .filter((card): card is Card => Boolean(card))
      .map((card) => ({
        id: card.id,
        type: "card",
        data: { title: card.title, status: card.status, focused: card.id === focusedId },
        position: { x: 0, y: 0 },
      }));

    const rawEdges: Edge[] = [];
    const seenEdges = new Set<string>();
    for (const id of component) {
      const card = cardById.get(id);
      if (!card) continue;
      for (const depId of card.depends_on_ids) {
        if (!component.has(depId)) continue;
        const edgeId = `${card.id}->${depId}`;
        if (seenEdges.has(edgeId)) continue;
        seenEdges.add(edgeId);
        rawEdges.push({
          id: edgeId,
          source: card.id,
          target: depId,
          markerEnd: { type: MarkerType.ArrowClosed, color: "#7a8793" },
          style: { stroke: "#7a8793", strokeWidth: 1.5 },
        });
      }
    }

    return layoutDependencyGraph(rawNodes, rawEdges);
  }, [component, cardById, focusedId]);

  const handleNodeClick = useCallback(
    (_event: unknown, node: Node) => {
      const card = cardById.get(node.id);
      if (card) onSelect(card);
    },
    [cardById, onSelect],
  );

  if (component.size <= 1) {
    return <p className="dependency-tree-empty">No dependency chain</p>;
  }

  return (
    <div className="dependency-tree-graph">
      <ReactFlow
        key={focusedId}
        nodes={layouted.nodes}
        edges={layouted.edges}
        nodeTypes={nodeTypes}
        onNodeClick={handleNodeClick}
        fitView
        fitViewOptions={{ padding: 0.2 }}
        nodesDraggable={false}
        nodesConnectable={false}
        elementsSelectable
        minZoom={0.2}
        maxZoom={2}
        proOptions={{ hideAttribution: true }}
      >
        <Background gap={16} size={1} color="#dfe5ea" />
        <Panel position="bottom-left">
          <div className="graph-legend" aria-label="Status legend">
            <span className="graph-legend-item">
              <span className="graph-legend-swatch status-todo" />
              Todo
            </span>
            <span className="graph-legend-item">
              <span className="graph-legend-swatch status-doing" />
              Doing
            </span>
            <span className="graph-legend-item">
              <span className="graph-legend-swatch status-done" />
              Done
            </span>
            <span className="graph-legend-item">
              <span className="graph-legend-swatch focused" />
              This card
            </span>
          </div>
        </Panel>
      </ReactFlow>
    </div>
  );
}

function optimisticMove(cards: Card[], cardId: string, status: Status, position: number): Card[] {
  const moving = cards.find((card) => card.id === cardId);
  if (!moving) return cards;

  const without = cards.filter((card) => card.id !== cardId);
  const target = without.filter((card) => card.status === status).sort(byPosition);
  target.splice(position, 0, { ...moving, status });

  return columns.flatMap((column) => {
    const list =
      column.status === status
        ? target
        : without.filter((card) => card.status === column.status).sort(byPosition);
    return list.map((card, index) => ({ ...card, position: index }));
  });
}
