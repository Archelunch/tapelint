import { ax } from "@ax-llm/ax";

export const invertedSolver = ax(
  'document:string -> final_answer:number "Final balance", steps:string[] "Trace"'
);
