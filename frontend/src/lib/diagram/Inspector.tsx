import { useEffect, useState, type ReactNode } from "react";
import Btn from "../Btn";
import {
  descendantsOf,
  canContain,
  ER_CARDS,
  isGroup,
  KIND_SPECS,
  UNLABELLED_SHAPES,
  type Direction,
  type GraphDoc,
  type GraphEdge,
  type GraphNode,
} from "./model";
import { hasUmlDetails, isUml, propertiesProblem, splitProperty, UML_BARE, UML_GLYPHS } from "./uml";

/** Shared form controls, styled once for both inspectors. */
export function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="flex flex-col gap-1 text-[11px] text-muted">
      {label}
      {children}
    </label>
  );
}
export const inputClass =
  "bg-surface border border-edge rounded px-2 py-1 text-xs text-primary focus:outline-none focus:border-accent";

export const DIRECTIONS: { value: Direction; label: string }[] = [
  { value: "TB", label: "Top to bottom" },
  { value: "LR", label: "Left to right" },
  { value: "BT", label: "Bottom to top" },
  { value: "RL", label: "Right to left" },
];

/**
 * An input that reports only when editing ends (blur or Enter). For class and
 * entity names, where every change re-keys the node, committing per keystroke
 * would rewrite the name under the cursor.
 */
function CommitInput({ value, onCommit, label }: { value: string; onCommit: (v: string) => void; label: string }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft.trim() && draft !== value) onCommit(draft);
    else setDraft(value);
  };
  return (
    <input
      className={inputClass}
      aria-label={label}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") setDraft(value);
      }}
    />
  );
}

/** One item per line, blank lines dropped. */
function Lines({ label, value, onChange, placeholder }: { label: string; value: string[]; onChange: (v: string[]) => void; placeholder: string }) {
  return (
    <Field label={label}>
      <textarea
        className={`${inputClass} font-mono min-h-[72px] resize-y`}
        value={value.join("\n")}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value.split("\n"))}
        onBlur={(e) => onChange(e.target.value.split("\n").map((l) => l.trim()).filter(Boolean))}
        spellCheck={false}
      />
    </Field>
  );
}

type Row = [key: string, value: string];
const toRows = (lines: string[]): Row[] => lines.map((l) => splitProperty(l) ?? [l, ""]);
const toLines = (rows: Row[]) => rows.filter(([k, v]) => k.trim() || v.trim()).map(([k, v]) => `${k.trim()}: ${v}`);

/**
 * Name and value pairs. A half-typed row lives only here: the diagram is told
 * once every row is one it can keep.
 */
export function PropertiesField({ value, onChange }: { value: string[]; onChange: (lines: string[]) => void }) {
  const [rows, setRows] = useState<Row[]>(() => toRows(value));
  const same = JSON.stringify(value);
  useEffect(() => {
    // Undo or an accepted update changed them from outside.
    const outside = JSON.parse(same) as string[];
    setRows((now) => (JSON.stringify(toLines(now)) === same ? now : toRows(outside)));
  }, [same]);
  const problem = propertiesProblem(toLines(rows));

  const change = (next: Row[]) => {
    setRows(next);
    const lines = toLines(next);
    if (!propertiesProblem(lines)) onChange(lines);
  };
  const edit = (i: number, part: 0 | 1, text: string) =>
    change(rows.map((r, j) => (j !== i ? r : part === 0 ? [text, r[1]] : [r[0], text])));

  return (
    <div className="flex flex-col gap-1 text-[11px] text-muted" role="group" aria-label="Properties">
      Properties
      {rows.map(([k, v], i) => (
        <div key={i} className="flex gap-1">
          <input className={`${inputClass} w-20`} aria-label={`Property ${i + 1} name`} placeholder="name" value={k} onChange={(e) => edit(i, 0, e.target.value)} />
          <input className={`${inputClass} flex-1 min-w-0`} aria-label={`Property ${i + 1} value`} placeholder="value" value={v} onChange={(e) => edit(i, 1, e.target.value)} />
          <button type="button" className="px-1 cursor-pointer hover:text-danger" aria-label={`Remove property ${i + 1}`} onClick={() => change(rows.filter((_, j) => j !== i))}>
            ×
          </button>
        </div>
      ))}
      {problem && (
        <p role="alert" className="text-danger">
          {problem} The last valid properties are kept until this is fixed.
        </p>
      )}
      <Btn small type="button" onClick={() => setRows([...rows, ["", ""]])}>
        + Property
      </Btn>
    </div>
  );
}

/** What a read-only diagram shows about the element that is selected. */
export function ElementDetails({ doc, node, children }: { doc: GraphDoc; node: GraphNode; children?: ReactNode }) {
  const type = KIND_SPECS[doc.kind].shapes.find((s) => s.value === node.shape)?.label ?? node.shape;
  return (
    <div className="flex flex-col gap-2 text-xs break-words">
      <h3 className="font-semibold">{node.label || type}</h3>
      <div className="text-[11px] text-muted">
        {type}
        {node.stereotype ? ` «${node.stereotype}»` : ""}
      </div>
      {!!node.properties?.length && (
        <dl className="text-[11px]">
          {node.properties.map((line) => {
            const [k, v] = splitProperty(line) ?? [line, ""];
            return (
              <div key={k}>
                <dt className="inline text-muted">{k}: </dt>
                <dd className="inline">{v}</dd>
              </div>
            );
          })}
        </dl>
      )}
      {children}
    </div>
  );
}

export interface GraphInspectorProps {
  doc: GraphDoc;
  node: GraphNode | null;
  edge: GraphEdge | null;
  /** Why the last typed value was refused. */
  problem?: string | null;
  /** Shown with a selected node. */
  nodeExtra?: ReactNode;
  onNode(id: string, patch: Partial<Omit<GraphNode, "id">>, coalesce?: string): void;
  onParent(id: string, parent: string | undefined): void;
  onEdge(id: string, patch: Partial<Omit<GraphEdge, "id">>, coalesce?: string): void;
  onReverse(id: string): void;
  onDirection(d: Direction): void;
  onDelete(): void;
}

export default function GraphInspector(p: GraphInspectorProps) {
  const spec = KIND_SPECS[p.doc.kind];
  const uml = isUml(p.doc.kind);
  const problem = p.problem && (
    <p role="alert" className="text-[11px] text-danger">
      {p.problem}
    </p>
  );
  const nameOf = (id: string) => p.doc.nodes.find((n) => n.id === id)?.label || id;

  if (p.node) {
    const n = p.node;
    const groups = p.doc.nodes.filter((g) => isGroup(p.doc, g) && !descendantsOf(p.doc, n.id).has(g.id));
    const group = isGroup(p.doc, n);
    const holders = uml ? groups.filter((g) => canContain(p.doc.kind, g.shape, n.shape)) : groups;
    // A UML element can become another of its own sort; a placed component's
    // type is fixed by the library.
    const types = uml
      ? spec.shapes.filter((s) => spec.groupShapes.includes(s.value) === group && !UML_GLYPHS.has(s.value))
      : spec.shapes.filter((s) => !spec.groupShapes.includes(s.value) && !UNLABELLED_SHAPES.has(s.value));
    const retypable = uml ? !UML_GLYPHS.has(n.shape) && !n.component : !group && !UNLABELLED_SHAPES.has(n.shape);
    return (
      <div className="flex flex-col gap-3">
        <h3 className="text-xs font-semibold">{spec.shapes.find((s) => s.value === n.shape)?.label ?? n.shape}</h3>
        {problem}
        {!UNLABELLED_SHAPES.has(n.shape) && (
          <Field label={spec.namedById ? "Name (letters, digits, _)" : UML_BARE.has(n.shape) ? "Name (optional)" : "Label"}>
            {spec.namedById ? (
              <CommitInput label="Name" value={n.label} onCommit={(label) => p.onNode(n.id, { label })} />
            ) : (
              <input
                className={inputClass}
                aria-label="Name"
                value={n.label}
                onChange={(e) => p.onNode(n.id, { label: e.target.value }, `label:${n.id}`)}
              />
            )}
          </Field>
        )}
        {retypable && types.length > 1 && (
          <Field label="Type">
            <select
              className={inputClass}
              value={n.shape}
              onChange={(e) => p.onNode(n.id, { shape: e.target.value })}
            >
              {types.map((s) => (
                <option key={s.value} value={s.value}>
                  {s.label}
                </option>
              ))}
            </select>
          </Field>
        )}
        {uml && hasUmlDetails(n.shape) && (
          <>
            <Field label="Stereotype">
              <input
                className={inputClass}
                aria-label="Stereotype"
                value={n.stereotype ?? ""}
                onChange={(e) => p.onNode(n.id, { stereotype: e.target.value || undefined }, `stereo:${n.id}`)}
              />
            </Field>
            <PropertiesField
              key={n.id}
              value={n.properties ?? []}
              onChange={(lines) => p.onNode(n.id, { properties: lines.length ? lines : undefined }, `props:${n.id}`)}
            />
          </>
        )}
        {spec.hasAttributes && (
          <Lines
            label={p.doc.kind === "er" ? "Attributes (type name PK|FK|UK)" : n.shape === "enum" ? "Values" : "Attributes"}
            placeholder={p.doc.kind === "er" ? "string email UK" : "+String name"}
            value={n.attributes}
            onChange={(attributes) => p.onNode(n.id, { attributes }, `attrs:${n.id}`)}
          />
        )}
        {spec.hasMethods && n.shape !== "enum" && (
          <Lines
            label="Methods"
            placeholder="+save() bool"
            value={n.methods}
            onChange={(methods) => p.onNode(n.id, { methods }, `methods:${n.id}`)}
          />
        )}
        {(uml ? holders.length > 0 : spec.groupShapes.length > 0) && (
          <Field label="Inside">
            <select
              className={inputClass}
              value={n.parent ?? ""}
              onChange={(e) => p.onParent(n.id, e.target.value || undefined)}
            >
              <option value="">(top level)</option>
              {holders.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.label || g.id}
                </option>
              ))}
            </select>
          </Field>
        )}
        {p.nodeExtra}
        <Btn small variant="danger-outline" onClick={p.onDelete}>
          Delete
        </Btn>
      </div>
    );
  }

  if (p.edge) {
    const e = p.edge;
    return (
      <div className="flex flex-col gap-3">
        <h3 className="text-xs font-semibold">
          {nameOf(e.source)} → {nameOf(e.target)}
        </h3>
        {problem}
        {spec.rels.length > 1 && (
          <Field label="Relationship">
            <select className={inputClass} value={e.rel} onChange={(ev) => p.onEdge(e.id, { rel: ev.target.value })}>
              {spec.rels.map((r) => (
                <option key={r.value} value={r.value}>
                  {r.label}
                </option>
              ))}
            </select>
          </Field>
        )}
        {!(p.doc.kind === "usecase" && (e.rel === "include" || e.rel === "extend")) && !(uml && e.rel === "anchor") && (
          <Field label={p.doc.kind === "state" ? "Event / guard" : p.doc.kind === "activity" ? "Guard, e.g. [approved]" : e.rel === "path" ? "Protocol" : "Label"}>
            <input
              className={inputClass}
              aria-label="Edge label"
              value={e.label}
              onChange={(ev) => p.onEdge(e.id, { label: ev.target.value }, `elabel:${e.id}`)}
            />
          </Field>
        )}
        {spec.cards === "free" && (
          <div className="grid grid-cols-2 gap-2">
            <Field label={`At ${nameOf(e.source)}`}>
              <input className={inputClass} placeholder="1" value={e.sourceCard} onChange={(ev) => p.onEdge(e.id, { sourceCard: ev.target.value }, `sc:${e.id}`)} />
            </Field>
            <Field label={`At ${nameOf(e.target)}`}>
              <input className={inputClass} placeholder="0..*" value={e.targetCard} onChange={(ev) => p.onEdge(e.id, { targetCard: ev.target.value }, `tc:${e.id}`)} />
            </Field>
          </div>
        )}
        {spec.cards === "er" && (
          <>
            <Field label={`${nameOf(e.source)} side`}>
              <select className={inputClass} value={e.sourceCard} onChange={(ev) => p.onEdge(e.id, { sourceCard: ev.target.value })}>
                {ER_CARDS.map((c) => (
                  <option key={c.value} value={c.value}>
                    {c.label}
                  </option>
                ))}
              </select>
            </Field>
            <Field label={`${nameOf(e.target)} side`}>
              <select className={inputClass} value={e.targetCard} onChange={(ev) => p.onEdge(e.id, { targetCard: ev.target.value })}>
                {ER_CARDS.map((c) => (
                  <option key={c.value} value={c.value}>
                    {c.label}
                  </option>
                ))}
              </select>
            </Field>
          </>
        )}
        <div className="flex gap-2">
          <Btn small onClick={() => p.onReverse(e.id)}>
            Reverse
          </Btn>
          <Btn small variant="danger-outline" onClick={p.onDelete}>
            Delete
          </Btn>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <h3 className="text-xs font-semibold">{spec.title}</h3>
      <Field label="Direction">
        <select className={inputClass} value={p.doc.direction} onChange={(e) => p.onDirection(e.target.value as Direction)}>
          {DIRECTIONS.filter((d) => !uml || d.value === "TB" || d.value === "LR").map((d) => (
            <option key={d.value} value={d.value}>
              {d.label}
            </option>
          ))}
        </select>
      </Field>
      <ul className="text-[11px] text-muted list-disc pl-4 space-y-1">
        <li>Add shapes from the toolbar.</li>
        <li>Drag from a node's edge dot to another node to connect them.</li>
        <li>Double-click a label to rename it.</li>
        {spec.groupShapes.length > 0 && (
          <li>
            Drop a shape onto a{" "}
            {spec.shapes
              .filter((s) => spec.groupShapes.includes(s.value))
              .map((s) => s.label.toLowerCase())
              .join(" or ")}{" "}
            to put it inside.
          </li>
        )}
        <li>Select something to edit it here; Delete removes it.</li>
      </ul>
    </div>
  );
}
