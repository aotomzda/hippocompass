import { Plugin } from "@opencode/plugin"
import { readFileSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"

const BASE = process.env.HIPPOCOMPASS_SERVER_URL ?? "http://127.0.0.1:4280"

function password() {
  if (process.env.HIPPOCOMPASS_PASSWORD) return process.env.HIPPOCOMPASS_PASSWORD
  const dataDir =
    process.env.HIPPOCOMPASS_DATA_DIR ??
    join(process.env.XDG_DATA_HOME ?? join(homedir(), ".local/share"), "hippocompass")
  return readFileSync(join(dataDir, "password"), "utf8").trim()
}

async function call(method: string, path: string, body?: unknown) {
  const headers: Record<string, string> = {
    authorization: "Basic " + Buffer.from(`hippocompass:${password()}`).toString("base64"),
    "x-hippocompass-origin": "chat",
  }
  if (body !== undefined) headers["content-type"] = "application/json"
  const res = await fetch(BASE + path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  const text = await res.text()
  if (!res.ok) throw new Error(`${method} ${path} failed (${res.status}): ${text}`)
  return text ? JSON.parse(text) : null
}

function ok(value: unknown, metadata?: Record<string, unknown>) {
  return { content: JSON.stringify(value, null, 2), ...(metadata ? { metadata } : {}) }
}

const idSchema = {
  type: "object",
  properties: {
    id: { type: "number", description: "Thought id" },
  },
  required: ["id"],
  additionalProperties: false,
}

const thoughtFields = {
  title: { type: "string", description: "Short, clear title of the thought" },
  note_markdown: { type: "string", description: "Markdown note body (optional)" },
  thought_type: { type: "string", description: "Optional type label, e.g. concept, word, language" },
  tags: {
    type: "array",
    items: { type: "string" },
    description: "Optional tags",
  },
}

export default Plugin.define({
  id: "hippocompass",
  async setup(ctx) {
    await ctx.tool.transform((editor) => {
      editor.add({
        name: "hippocompass_graph",
        description:
          "Read the whole Hippocompass thought graph: all thoughts (with notes, tags, types) and all links (child = parent→child hierarchy; jump = associative/parallel).",
        input: { type: "object", properties: {}, additionalProperties: false },
        options: { codemode: false },
        execute: async () => ok(await call("GET", "/api/graph")),
      })

      editor.add({
        name: "hippocompass_search",
        description:
          "Search Hippocompass thoughts by text (case-insensitive across title, note, tags, type). Returns matching thoughts and links touching them.",
        input: {
          type: "object",
          properties: {
            query: { type: "string", description: "Text to look for" },
          },
          required: ["query"],
          additionalProperties: false,
        },
        options: { codemode: false },
        execute: async (input: { query: string }) => {
          const graph = await call("GET", "/api/graph")
          const q = String(input.query ?? "").trim().toLowerCase()
          const thoughts = (graph.thoughts ?? []).filter((t: any) => {
            const haystack = [t.title, t.note_markdown, t.thought_type, ...(t.tags ?? [])]
              .filter(Boolean)
              .join("\n")
              .toLowerCase()
            return !q || haystack.includes(q)
          })
          const ids = new Set(thoughts.map((t: any) => t.id))
          const links = (graph.links ?? []).filter((l: any) => ids.has(l.source) || ids.has(l.target))
          return ok({ thoughts, links })
        },
      })

      editor.add({
        name: "hippocompass_create_thought",
        description:
          "Create a thought in the Hippocompass graph. Returns the created thought including its id. Use links to place it in the graph.",
        input: {
          type: "object",
          properties: thoughtFields,
          required: ["title"],
          additionalProperties: false,
        },
        options: { codemode: false },
        execute: async (input: any) => {
          const created = await call("POST", "/api/thoughts", {
            title: input.title,
            note_markdown: input.note_markdown ?? "",
            thought_type: input.thought_type ?? null,
            tags: input.tags ?? [],
          })
          return ok(created, { hippocompass: { kind: "create_thought", id: created.id, title: created.title } })
        },
      })

      editor.add({
        name: "hippocompass_update_thought",
        description:
          "Update an existing thought's title, markdown note, type, or tags. Only provided fields change.",
        input: {
          type: "object",
          properties: {
            id: { type: "number", description: "Thought id to update" },
            ...thoughtFields,
          },
          required: ["id"],
          additionalProperties: false,
        },
        options: { codemode: false },
        execute: async (input: any) => {
          const { id, ...patch } = input
          const updated = await call("PATCH", `/api/thoughts/${id}`, patch)
          return ok(updated, { hippocompass: { kind: "update_thought", id: updated.id, title: updated.title } })
        },
      })

      editor.add({
        name: "hippocompass_create_link",
        description:
          "Link two thoughts. kind='child' means source is a parent of target (hierarchy; multiple parents allowed). kind='jump' is an associative/parallel link (e.g. translation or related idea). Optional label and color.",
        input: {
          type: "object",
          properties: {
            source_id: { type: "number", description: "Source thought id (parent for child links)" },
            target_id: { type: "number", description: "Target thought id (child for child links)" },
            kind: { type: "string", enum: ["child", "jump"] },
            label: { type: "string", description: "Optional relation label" },
            color: { type: "string", description: "Optional hex color" },
          },
          required: ["source_id", "target_id", "kind"],
          additionalProperties: false,
        },
        options: { codemode: false },
        execute: async (input: any) => {
          const created = await call("POST", "/api/links", {
            source_id: input.source_id,
            target_id: input.target_id,
            kind: input.kind,
            label: input.label ?? null,
            color: input.color ?? null,
          })
          return ok(created, {
            hippocompass: {
              kind: "create_link",
              id: created.id,
              source: created.source,
              target: created.target,
              link_kind: created.kind,
            },
          })
        },
      })

      editor.add({
        name: "hippocompass_delete_link",
        description: "Delete a link by its id.",
        input: idSchema,
        options: { codemode: false },
        execute: async (input: { id: number }) => {
          await call("DELETE", `/api/links/${input.id}`)
          return ok({ deleted_link: input.id })
        },
      })

      editor.add({
        name: "hippocompass_delete_thought",
        description: "Delete a thought by its id (cascades its links). Prefer ask before deleting unless undoing.",
        input: idSchema,
        options: { codemode: false },
        execute: async (input: { id: number }) => {
          await call("DELETE", `/api/thoughts/${input.id}`)
          return ok({ deleted_thought: input.id })
        },
      })
    })
  },
})
