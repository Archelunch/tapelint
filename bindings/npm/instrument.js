"use strict";

// One recorder per serial group of attempts. Never replace global fetch.
function instrument(task, {replicate = 0} = {}, readRequest) {
  const {capture, captureResponse, instrument: fromIndex} = require("./index.js");
  if (!readRequest) return fromIndex(task, {replicate});
  const attempts = [];
  let closed = false;
  return {
    fetch(send = globalThis.fetch) {
      return async (url, init) => {
        if (closed) return send(url, init);
        const {kind, request} = readRequest(init?.body ?? await url.clone().text());
        const row = {request, transport: "error"};
        attempts.push(row);
        // Leave the original response, including the body stream, to the application.
        const response = await send(url, init);
        if (response.ok) {
          try {
            Object.assign(row, captureResponse(kind, await response.clone().text()));
          } catch {
            row.transport = "unsupported_response";
          }
        }
        row.http = response.status;
        return response;
      };
    },

    finish(application) {
      if (closed) throw new Error("capture already finished");
      if (!attempts.length) throw new Error("no attempts captured; check client wiring and caching");
      const run = capture();
      attempts.forEach(({raw, request, ...fields}, index) => {
        if (index === attempts.length - 1 && application !== undefined) fields.application = application;
        run.record(task, raw ?? null, {...fields, index, replicate}, request);
      });
      closed = true;
      attempts.length = 0;
      return run;
    }
  };
}

module.exports.instrument = instrument;
