import { describe, expect, it } from "vitest";
import { autoLayout } from "./layout";
import { parseDiagram, serializeDiagram } from "./mermaid";
import type { GraphDoc } from "./model";

/**
 * Pins what the five original graph kinds parse to, lay out as and write, as
 * captured before the UML kinds were added (TS-21 of track
 * `uml_diagram_library_20261222`). A difference here means a shared change
 * altered an existing diagram.
 */
const SOURCES: Record<Exclude<GraphDoc["kind"], "activity" | "deployment">, string> = {
  class: `classDiagram
  direction LR
  class Order {
    +String id
    -Money total
    +submit() bool
  }
  class Payable {
    <<interface>>
    +pay()
  }
  class Status {
    <<enumeration>>
    OPEN
    CLOSED
  }
  Order "1" *-- "many" Line : lines
  Order ..|> Payable
  Order --> Status`,
  flowchart: `flowchart LR
  subgraph intake ["Intake desk"]
    a(["Start"]) --> b["Record #quot;claim#quot;"]
    b --> c{"Complete?"}
  end
  c -->|"yes"| d[("Claims")]
  c -.->|"no"| e[/"Ask caller"/]
  e ==> b
  d --- f(("Done"))
  f -.- g("Review")`,
  state: `stateDiagram-v2
  [*] --> Draft
  state "In review" as Review {
    [*] --> Reading
    Reading --> [*] : done
  }
  state pick <<choice>>
  Draft --> Review : submit
  Review --> pick
  pick --> Draft : rejected
  pick --> [*] : accepted`,
  er: `erDiagram
  CUSTOMER {
    string name
    int id PK
  }
  CUSTOMER ||--o{ ORDER : places
  ORDER }|..|| ADDRESS : "ships to"`,
  usecase: `flowchart LR
  %% sebenza:kind usecase
  op["«actor» Operator"]
  subgraph sys ["Console"]
    login(["Log in"])
    audit(["View audit log"])
  end
  op --- login
  op --> audit
  audit -.->|"«include»"| login`,
};

const parsed = (src: string): GraphDoc => {
  const { doc } = parseDiagram(src);
  if (!doc || doc.kind === "sequence") throw new Error("the golden source must open on the canvas");
  return doc;
};

const byId = (doc: GraphDoc) => [...doc.nodes].sort((a, b) => a.id.localeCompare(b.id));

describe("goldens for the original graph kinds", () => {
  it.each(Object.entries(SOURCES))("%s parses, lays out and serializes as captured", async (kind, src) => {
    const doc = parsed(src);
    expect(doc.kind).toBe(kind);
    const model = JSON.stringify(doc, null, 2) + "\n";
    const plain = serializeDiagram(doc) + "\n";
    const laidOut = serializeDiagram(autoLayout(doc)) + "\n";
    await expect(model).toMatchFileSnapshot(`./fixtures/${kind}.model.json`);
    await expect(plain).toMatchFileSnapshot(`./fixtures/${kind}.plain.mmd`);
    await expect(laidOut).toMatchFileSnapshot(`./fixtures/${kind}.laidout.mmd`);
    // Reopening what was written keeps every node and position. Statement
    // order is not kept for state diagrams, and carries no meaning.
    expect(byId(parsed(laidOut))).toEqual(byId(autoLayout(doc)));
  });
});
