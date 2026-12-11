export interface AgentTextStatement {
  file: string;
  index: number;
  firstLine: number;
  lastLine: number;
  text: string;
  category:
    | "duplicate_code_or_type"
    | "mechanism_enforceable"
    | "subjective_judgement";
  reason: string;
}

export interface AgentTextDocument {
  file: string;
  bytes: number;
  lines: number;
  statements: AgentTextStatement[];
}

export interface AgentTextAudit {
  schemaVersion: 2;
  generatedAt: string;
  root: string;
  scope: string[];
  exclusions: string[];
  accessEvidence: {
    inventoryRead: string;
    agentInstructionFilesFound: string[];
    conversationTranscriptAvailable: boolean;
    systemPromptFileAccessAvailable: boolean;
    priorDocumentOpens: string;
    limitation: string;
  };
  documents: AgentTextDocument[];
  counts: Record<AgentTextStatement["category"], number>;
  blindAblation: {
    preregisteredRule: string;
    minimumMedianDelta: number;
    missingIndependentJudge: string;
    conditions: [string, string, string];
    repetitionsPerCondition: number;
    tasks: string[];
    pressureTests: string[];
    rubric: {
      dimensions: string[];
      scale: string;
      automaticChecks: string;
    };
    requiredIsolation: string;
    result: {
      status: "blocked" | "complete";
      repetitionsCompleted: { A: number; B: number; C: number };
      scores: { A: number[]; B: number[]; C: number[] };
      medians: { A: number | null; B: number | null; C: number | null };
      independentJudge: {
        provider: string;
        model: string;
        health: string;
      };
      reason: string;
    };
  };
}

export function collectAgentTextFiles(directory?: string): Promise<string[]>;
export function auditAgentText(): Promise<AgentTextAudit>;
