# Code Mode

Source: https://anoma.ly/notes/codemode

Agents interact with the world through tools. As you demand more of agents, the standard machinery of tool calling breaks down. We've been investing in a technique called Code Mode to solve this problem, and it's now a fundamental part of OpenCode.

## Agents love code

All agents work the same way: you provide tools upfront, and they can decide to call one of those tools while processing your prompt. This upfront registry costs context, and it gets worse the more tools you have. We want agents to help with all of our problems, so we want to provide them with as many tools as possible without bloating context.

Imagine booting your computer and having to run all of your applications at startup! Whenever you need to do something, you move your cursor across hundreds (if not thousands) of apps to find the one you need. That's how agents feel when you give them too many tools. Not only does it cost context, they lose the ability to choose the best tools for the job.

Agents also want the ability to construct complex flows. They want to fetch data from a webpage, extract a list of items, and filter them to only the things they need. They can do this with individual tool calls, but it's slow: each call requires the model to run and move the flow forward through every single step.

Agents love code. They want to code! That's why we built Code Mode deeply into OpenCode as the primary way to interact with tools.

With Code Mode, the agent uses a single tool called execute to execute JavaScript code. Within these scripts, it can call any tool like a normal function. Here's an example of checking who broke tests and posting to slack:

```js
const test = await tools.shell({ command: "test app.blood" })

if (test.exitCode !== 0) {
  const author = await tools.shell({ command: "author app.blood" })
  await tools.slack.post_message({
    channel: "#bleeds",
    text: `${author.output.trim()}, why did you break this?`,
  })
}
```

How can it write this script without knowing about the slack tools? It can't; first it needs to use a builtin search function. By default tools are not loaded upfront, and the model is told to search for tools that help with the task. search is available inside of codemode, so it first executes a script to search for tools, and if it finds them, it then writes the script with all the knowledge about them.

This works well because once it knows about those specific tools, it doesn't have to search for them again! It only has to do that once, so we've turned tools into a lazy-loaded flow that completely solves the problem of eating all of your tokens.

Session
1
YOU
Run the app's tests. If they fail, ask whoever broke it in #bleeds.

2
execute{ code }-
return search("slack")

tools.slack.post_message
tools.slack.read_message

3
execute{ code }-
const test = await tools.shell(…)
if (test.exitCode !== 0) {
const author = await tools.shell(…)
await tools.slack.post_message(…)
}

"Posted in #bleeds"

4
OPENCODE
Tests failed. I asked the author about it in #bleeds.

Tools in context234
execute{ code }
search(query)built in

tools.shell{ command }built in

nothing else loaded
tools.slack.post_message{ channel, text }

tools.slack.read_message{ channel, ts }

slack mcp·012 of 30 loaded

Open models like Kimi 3.1 pro, DeepSeek 4.1 flash, and GLM 5.3 work well also. On DeepSWE, across 113 real-repo tasks and three open models, Code Mode matched normal tool calling on pass rate while taking about 15% fewer steps and reading about 18% fewer tokens.

It's also faster! When the agent directly manages tools, it's woken up every single time a tool is finished and it must process the result and move to the next step. When all of that is in code, there is no need for extra turns.

Look at this comparison using the slack example from before:

Direct tool calls
YOU
Run the app's tests. If they fail, ask whoever broke it in #bleeds.

1
shelltest app.blood

1 failing

2
shellauthor app.blood

dax

3
slack_post_message#bleeds, …

posted

4
Posted in #bleeds.

01234 model turns0.0 s

Code Mode
YOU
Run the app's tests. If they fail, ask whoever broke it in #bleeds.

1
execute{ code }

return search("slack")

2 tools found

2
execute{ code }

const test = await tools.shell(…)
if (test.exitCode !== 0) {
const author = await tools.shell(…)
await tools.slack.post_message(…)
}

"Posted in #bleeds"

012 model turns0.0 s

Why can't we just write little programs and use bash to run them? Honestly, you can get pretty far with that. The problem is it doesn't allow for many more interesting features that we can now do with Code Mode which are explained below.

As of today, all tools (including builtins like shell) run through code mode in OpenCode.

## PsychoScript

We need a way to run arbitrary code for Code Mode, so we built PsychoScript: a bytecode virtual machine that runs a subset of JavaScript. It supports all of JavaScript's mainstream features, but avoids a lot of the rarer features and behaviors.

Scripts run directly in-process. This is possible because it's simple and lightweight. Spawning a thread or process adds overhead and complexity, and we find that when we can avoid complexity it pays dividends across the system.

While we spun PsychoScript out into its own project for fun, it turns out to be very useful in a lot of other ways. As we are reimplementing our projects in native languages, we are able to use it as a scripting layer for plugins and other dynamic code.

Another benefit is designing the hosting in a way that allows scripts to be flexible. Models don't write perfect code, and if it fails it costs tokens to write the code mode script again. This is especially important for OpenCode, where we support all models including smaller ones.

Two examples of this: search is a builtin function inside of code mode scripts to search for tools. Some models occasionally write tools.search despite instructions to use search. We made tools.search and search equivalent to make this work.

A more compelling example is how we treat arguments to tools: models often forget to await async values when calling tools. They write code like tools.get_item({ name: Bun.file("name.txt").text() }), but that file API returns a promise! We built PsychoScript's host integration so we can resolve the promise automatically.

We spent a lot of time studying real code mode scripts in the wild and fine-tuning these behaviors to be as token-efficient as possible.

## Durability

Once you start using code mode, you realize how useful it is to give the model a little computer. You start creating complex flows everywhere. These scripts usually run in the background, performing long-running tasks like processing a big list of items while you continue to prompt.

We release new versions of OpenCode often, but this causes a problem: it requires restarting the OpenCode server which interrupts all your code mode scripts. This friction is unacceptable so we made code mode durable. Restarting suspends any running scripts and resumes them after restarting right where they left off.

We built suspend & resume functionality as a core feature in PsychoScript. Any script can be suspended at any time, serialized to a file and written to disk. Later you can load it again and resume from where it left off. This works because we built our own bytecode virtual machine with this in mind.

Scriptrunningsuspendedrunningdone
12345
const issues = await tools.github.list_issues(…)
const crashes = issues.filter(…)
for (const issue of crashes)
await tools.github.add_issue_comment(…)
return `Replied to ${crashes.length} issues`

Memoryline 1"Replied to 4 issues"

OpenCode serverv1.4.23
runningrestarting gracefullystoppedstartingrunning

Diskemptyscript.snapshot

1Running
2Suspend
3Restart
4Resume

It gets tricky if the script has made external calls like reading a file or fetching a webpage. Those calls happen outside of the PsychoScript world so we can't suspend them. We allow the host to mark functions in a few ways:

Idempotent: an operation that can be restarted, like a GET request

Durable: an operation that hooks into suspend & resume to make it durable

Anything else throws a suspend error and the script is interrupted

One of the most common tools is shell. We made shells durable too! A shell tool survives a graceful restart: the process is handed off to the new OpenCode server. That means a code mode script doing complex shell tool calls continues to run even if you upgrade and restart OpenCode.

## Automations

OpenCode allows you to create automations which run on a schedule. You can wake up a session and prompt every time, but that costs tokens and a lot of times you just want a deterministic flow. We support saving code mode scripts as automated tasks, which means they have all the normal tools and functionality available!

You can easily save existing flows to automate work. They run with the exact same functionality. On top of that, we support MCP events which can trigger automations, so you can have an MCP event run a codemode script.

This provides a very flexible environment for prompting one-off tasks in a session, graduating workflows into automations when needed, and even reacting to events from the outside world.

Automations are still experimental (so no documentation) but we are going to graduate them soon. You can just ask your agent to create them, and view them on the "Automations" page from the sidebar.

## Making it model-friendly

We crafted code mode scripts to make sure agents are successful writing them. This includes all models including open models like DeepSeek flash 4.1 and GLM 5.3.

One example is making HTTP requests. Normally we provide a WebFetch tool to make HTTP requests. However, if you are writing JavaScript, these tool-based APIs are always inferior to the standard ones like fetch. That's why we allow fetch in code mode instead of forcing a WebFetch tool.

The same goes for working with files: while we provide our normal read, edit, and patch tools, we also provide a Bun-compatible filesystem API which is more natural to use.

However, some models are trained better for code mode. GPT models are trained to work exceedingly well in these environments, and Codex heavily uses code mode also. They even support something called "freeform" tools which are simply strings instead of structured tool calling. Gemini and Claude models work very well too.

Some models won't write JavaScript as reliably; however we've found the latest iterations of the most popular OSS models to work very well.

## The catalog

Internally our catalog holds all of the available tool definitions. These come from builtins, plugins, and MCP servers. The most common way to add tools is MCP servers. Some servers like Cloudflare provide thousands of tools!

The search function returns tools from this catalog. However, we can avoid frequent searching of common tools by eagerly loading them. We call this "pinning": a pinned tool is always included in the context like a normal tool. All builtin tools like shell are pinned.

We do a few other things to help guide the agent: each MCP namespace is described with a one-line header so the agent has an idea of what's available. Common verbs like list also don't work with naive substring matching, so we do a field-weighted BM25 search which helps improve accuracy.

## Future work

It's clear to us that we can do even more with code mode. We are experimenting with two other features to give agents more power: workflows and REPL.

### Workflows

Currently the tools available in code mode focus on the outside world: files, MCP servers, and more. There isn't an easy way to invoke agents.

Workflows adds two APIs to code mode scripts: agent() and llm(). agent creates a real subagent which can be reused, and llm does a one-shot prompt. These wait and return the final responses, allowing you to create complex flows in code that coordinate agents.

```js
const prs = await tools.github.list_pull_requests({
  owner: "anomalyco",
  repo: "opencode",
  state: "open",
})

const reviews = await Promise.all(
  prs.map((pr) =>
    agent(`Review PR #${pr.number}: ${pr.title}`, {
      model: "opencode/deepseek-v4.1-flash",
    }),
  ),
)

return await llm(
  `Synthesize these reviews into a report:\n\n${reviews.join("\n\n")}`,
  { model: "opencode/gemini-4-carbon#high" },
)
```

This is the kind of thing that bash scripts can't do: calling back into the system in the same coordinated flow. These kinds of flows avoid context bloat because the only thing that ends up in context is the final result of the script.

### REPL

Right now scripts execute in their own little sandboxes that are forgotten. The final result is put into context and any of the intermediate work is lost.

We are experimenting with a "REPL" mode where all top-level values persist across executions. If a script defines a variable items, the next script can reference it. In our experience agents often create ad-hoc helpers and reuse them many times in the session (SQL helpers, tool wrappers, and more).

Session
1
YOUFind the open crash reports.

2
execute{ code }4 lines-
const issues = await tools.github.list_issues(…)
const crashes = issues.filter((issue) =>
issue.title.toLowerCase().includes("crash"))
return `${crashes.length} crash reports`

"12 crash reports"in context

3
OPENCODEFound 12 open crash reports.

4
YOUAsk each one which version they're on.

5
execute{ code }2 lines-
for (const issue of crashes)
await tools.github.add_issue_comment(…)

REPL012
nothing defined
issuesArray(47)[{ number: 4142, title: "Add a --json flag", … }, …]

crashesArray(12)[{ number: 4127, title: "Crash on startup", … }, …]

kept between scripts·never in context

This allows agents to build up data outside of their context, and so far has shown pretty promising results. On our context-heavy and real repo evals, we cut input tokens by 15-20% with REPL mode and minor prompting to nudge the model.

We hope this provides the fastest and most token-efficient way to work with agents. If you want to learn more, ask your agent to look at OpenCode. All of our work is fully open-source.
