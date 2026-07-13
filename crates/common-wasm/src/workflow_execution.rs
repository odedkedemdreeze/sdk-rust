use crate::protos::temporal::api::common::v1::WorkflowExecution as ProtoWorkflowExecution;

/// Identifies a workflow execution by workflow and run ID.
#[derive(Clone, Debug, Default, Eq, PartialEq, bon::Builder)]
#[non_exhaustive]
#[builder(on(String, into), state_mod(vis = "pub"))]
pub struct WorkflowExecution {
    /// The workflow ID.
    pub workflow_id: String,
    /// The run ID, or an empty string when targeting the latest run.
    pub run_id: String,
}

impl From<ProtoWorkflowExecution> for WorkflowExecution {
    fn from(value: ProtoWorkflowExecution) -> Self {
        Self {
            workflow_id: value.workflow_id,
            run_id: value.run_id,
        }
    }
}

impl From<WorkflowExecution> for ProtoWorkflowExecution {
    fn from(value: WorkflowExecution) -> Self {
        Self {
            workflow_id: value.workflow_id,
            run_id: value.run_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_and_proto_round_trip() {
        let execution = WorkflowExecution::builder()
            .workflow_id("workflow-id")
            .run_id("run-id")
            .build();

        assert_eq!(
            WorkflowExecution::from(ProtoWorkflowExecution::from(execution.clone())),
            execution
        );
    }
}
