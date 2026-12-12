#!/usr/bin/env node
// The command line entry point; the program is built to dist/ (`pnpm build`).
import { main } from "../dist/main.js";

process.exitCode = await main(process.argv.slice(2));
