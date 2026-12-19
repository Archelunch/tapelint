import { z } from "zod";

const CausalStepSchema = z.object({
  step: z.number().int(),
  rule: z.string(),
  before: z.number(),
  op: z.string(),
  delta: z.number(),
  after: z.number(),
});

export const CausalLedgerSchema = z.object({
  steps: z.array(CausalStepSchema),
  final_answer: z.number(),
});

export interface LineItem {
  description: string;
  quantity: number;
  sku: string;
  unit_price: number;
}

export interface InvoiceDto {
  check_number: string;
  plan_id: string;
  work_hours: number;
  customer_notes: string;
  line_items: LineItem[];
}
