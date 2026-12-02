-- Answers to the eligibility interview, one row per case and question.
--
-- A question nobody has answered has no row: "missing" is never stored
-- as a value. "unknown" is the answer "weiß nicht". Question keys are the
-- stable identifiers defined in the application.

CREATE TABLE eligibility_answer (
    tenant_id uuid NOT NULL,
    case_id uuid NOT NULL,
    question text NOT NULL CHECK (question ~ '^[a-z][a-z_]*$'),
    answer text NOT NULL CHECK (answer IN ('yes', 'no', 'unknown')),
    PRIMARY KEY (tenant_id, case_id, question),
    FOREIGN KEY (tenant_id, case_id) REFERENCES tax_case (tenant_id, id)
);
