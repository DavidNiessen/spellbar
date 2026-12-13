/**
 * The script the plugin host evaluates in every plugin runtime: the SDK, React and the JSX
 * runtime, exposed to the modules `@spellbar/api`, `react` and `react/jsx-runtime` the host
 * provides, plus the web APIs the runtime lacks. Built by `scripts/build-runtime.mjs`.
 */

import * as React from "react";
import * as JsxRuntime from "react/jsx-runtime";
import { bridge } from "./bridge";
import { fetch, Headers, Response } from "./fetch";
import * as Api from "./index";
import { installPolyfills } from "./polyfills";
import { renderer } from "./runtime";
import { WebSocket } from "./websocket";

installPolyfills();
const global = globalThis as Record<string, unknown>;
global.fetch ??= fetch;
global.Headers ??= Headers;
global.Response ??= Response;
global.WebSocket ??= WebSocket;

bridge().setRenderer(renderer);

Object.defineProperty(globalThis, "__spellbarSdk", {
  value: Object.freeze({ api: Api, react: React, jsxRuntime: JsxRuntime }),
});
