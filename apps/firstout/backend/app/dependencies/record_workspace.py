from __future__ import annotations


from app.dependencies.provide import provide
from app.services.record_workspace import RecordWorkspaceService
from app.services.record_workspace_execute import RecordWorkspaceExecuteService


get_record_workspace_service = provide(RecordWorkspaceService)
get_record_workspace_execute_service = provide(RecordWorkspaceExecuteService)
