import { z } from "zod";

const CalcStepSchema = z.object({
  step: z.number().int(),
  lhs: z.number(),
  op: z.string(),
  result: z.number(),
  rhs: z.number(),
  rationale: z.string().max(40).describe("Short explanation"),
});

export const FinancialCalcSchema = z.object({
  steps: z.array(CalcStepSchema),
  final_answer: z.number(),
});

export interface ClinicalDosingCheck {
  patient_weight_kg: number;
  safe_to_administer: boolean;
  dose: number;
}

export interface ClinicalReport {
  dosing_check: ClinicalDosingCheck;
}
