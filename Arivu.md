# Arivu explained (simple English)

Based on the code at commit `7530c00`. Read from the code, not run live.

## 1. What is it?
Arivu is a small server that works as **memory for AI apps**. An AI saves notes into it. Later, any AI searches and reads only the small part it needs.

## 2. Compare with your Notion memory

| Notion memory | Arivu | Meaning |
|---|---|---|
| Markdown pages | `notes` table | The full note text |
| Memory Index | `notes` columns (title, type, tags, status, date) | What each note is |
| Memory Lookup (keywords you write) | `chunks_fts` (word search) + `chunks_vec` (meaning search) | Built automatically |
| Change log | `note_history` table | Old versions |
| AI opens a whole page | AI reads one section, max 1000 tokens | Saves tokens |

```mermaid
flowchart LR
  subgraph N[Notion way]
    Q1[Question] --> L[Lookup: keywords] --> I[Index: rows] --> P[Whole page loaded]
  end
  subgraph A[Arivu way]
    Q2[Question] --> S[Word search + meaning search] --> R[Short result lines] --> G[One section only]
  end
```

## 3. The big picture
```mermaid
flowchart TB
  AI[AI app: Claude, agents, others] -->|HTTPS + Bearer token| SEC[Security gate]
  SEC --> MCP[5 MCP tools]
  MCP --> M[Local models: embedder and reranker]
  MCP --> DB[(SQLite: memory.db)]
  MCP -. optional .-> QD[(Qdrant)]
  MD[Markdown or Notion export] --> IMP[import command] --> DB
```

## 4. Parts of the code

| File | Job |
|---|---|
| `main.rs` | Starts the server, runs commands |
| `http.rs` | Host check, rate limit, login |
| `auth.rs` | Creates and checks the token |
| `tools.rs` | The 5 tools and search logic |
| `models.rs` | Cuts notes into pieces, runs the AI models |
| `storage.rs` | Database work |
| `secrets.rs` | Blocks passwords and keys |
| `importer.rs` | Bulk loads markdown files |
| `vector_store.rs` | Optional Qdrant |
| `config.rs` | Settings |

## 5. Security gate (every request)
```mermaid
flowchart TD
  R[Request] --> H{Host allowed?}
  H -- no --> X1[403]
  H -- yes --> O{Origin header OK, if sent?}
  O -- no --> X1
  O -- yes --> L1{Under IP limit?}
  L1 -- no --> X2[429 wait]
  L1 -- yes --> T{Token correct?}
  T -- no --> F{Too many failures?}
  F -- yes --> X2
  F -- no --> X3[401]
  T -- yes --> L2{Under token limit?}
  L2 -- no --> X2
  L2 -- yes --> OK[Run the tool]
```
The server stores only a hash (fingerprint) of the token, never the token.

## 6. The 5 tools

| Tool | Does |
|---|---|
| `memory_save` | Add or update a note |
| `memory_search` | Find notes, returns up to 5 short lines |
| `memory_get` | Read a note section |
| `memory_recent` | Latest notes |
| `memory_forget` | Archive (hide) a note |

## 7. Saving a note
```mermaid
flowchart TD
  A[memory_save] --> B{Valid sizes, no secrets?}
  B -- no --> E[Reject]
  B -- yes --> C[Cut by headings into pieces of about 400 tokens]
  C --> D[Make a meaning vector for each piece]
  D --> F{No id, no supersedes, new title?}
  F -- yes --> G{How similar to old notes?}
  G -- 0.98 or more --> H[Similar to N. Use update. Nothing saved]
  G -- 0.86 or more --> I[Save as draft: Possible conflict]
  G -- lower --> J[Save]
  F -- no --> J
  I --> K[(One transaction: history, note, pieces, indexes)]
  J --> K
```
- Same title = update, even without an id.
- No `source` = saved as `draft`.
- The similarity check is skipped when Qdrant is used.

## 8. How a note is cut
```mermaid
flowchart LR
  N[Note] --> S1[Section: Summary] --> C1[Piece 1]
  N --> S2[Section: Decisions] --> C2[Piece 2]
  N --> S3[Big section] --> C3[Piece 3]
  S3 --> C4[Piece 4]
  C1 --> X[Each piece gets: Title > Heading, short summary]
```

## 9. Searching
```mermaid
flowchart TD
  Q[Question] --> V[Turn into vector]
  Q --> W[Word search FTS5, top 20]
  V --> M[Meaning search, top 20]
  W --> MIX[Merge both ranks: RRF]
  M --> MIX
  MIX --> RR{SEARCH_MODE = hybrid_rerank?}
  RR -- yes --> RE[Reranker reorders]
  RR -- no --> D[Keep best piece per note]
  RE --> D
  D --> GATE{Confident enough?}
  GATE -- yes --> OUT[id, title, summary, size]
  GATE -- no, soft --> WEAK[weak: 1 best guess]
  GATE -- no, hard --> LOW[Low match: closest ids]
```
- **Word search** finds exact words. **Meaning search** finds similar ideas.
- **RRF**: a note ranked high in both lists wins.
- **Gate**: stops the AI from trusting a bad result. The recommended gate `g4d` scores meaning similarity, matched words and word-search strength.
- Archived, deprecated and expired notes never appear.

## 10. Full chat flow
```mermaid
sequenceDiagram
  participant U as You
  participant AI
  participant A as Arivu
  U->>AI: Where did we stop?
  AI->>A: memory_search
  A-->>AI: short lines with ids
  AI->>A: memory_get(id, section)
  A-->>AI: one section
  AI-->>U: answer
  AI->>A: memory_save(id, new text)
  A-->>AI: saved
```

## 11. Reading
- Without a section name, `memory_get` returns **only the first section** and says `truncated: true`.
- With a section name, it returns that section. The cap is 1000 tokens.

## 12. Life of a note
```mermaid
stateDiagram-v2
  [*] --> canonical: saved with source
  [*] --> draft: no source or conflict
  draft --> canonical: updated with source
  canonical --> deprecated: replaced by supersedes
  canonical --> archived: memory_forget
  draft --> archived: memory_forget
```
Forget hides the note. The text stays in the database, but its search pieces are removed.

## 13. Database
```mermaid
erDiagram
  notes ||--o{ note_history : "old versions"
  notes ||--o{ chunks : "cut into"
  chunks ||--|| chunks_fts : "word index"
  chunks ||--|| chunks_vec : "meaning index"
  notes {
    int id
    text title
    text markdown
    text tags
    text status
    int archived
  }
  chunks {
    int id
    int note_id
    text section
    text summary
    text content
  }
```
A `meta` table remembers which embedding model built the vectors.

## 14. Import from Notion
```mermaid
flowchart TD
  A[Export folder] --> B[Clean Notion titles]
  B --> C[Drop Change log sections]
  C --> D[Drop sections with secrets]
  D --> E{--apply given?}
  E -- no --> R[Report only]
  E -- yes --> F{Text changed since last import?}
  F -- no --> S[Skip]
  F -- yes --> G[Cut, embed, save]
  G --> M[Mark notes missing from export]
```

## 15. Commands
`init-token`, `rotate-token`, `serve`, `import <dir> --audit`, `import <dir> --apply`, `reindex`

## 16. Things to watch
- **Set the search settings together.** Use `SEARCH_MODE=hybrid`, `GATE_TYPE=g4d`, `LOW_MATCH_THRESHOLD=0.90`, `GATE_SOFT=1`. From reading the code, `hybrid` with the default gate `raw` would mark every result as low match (not tested).
- Code defaults differ from the recommended values (`hybrid_rerank`, `raw`).
- To update safely, read every section first, because save replaces the whole note.
- Login is a fixed token only. Apps that need OAuth may not connect.