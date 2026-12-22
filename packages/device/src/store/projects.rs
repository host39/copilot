//! Projects and the tool servers they enable.

use async_trait::async_trait;
use copilot_core::{
    ChatId, DomainResult, FileId, Project, ProjectId, ProjectQuery, ProjectRepository, UserId,
};
use copilot_records::rows::ProjectRow;
use rusqlite::params;

use crate::store::Store;
use crate::store::db::{Db, fields, list};
use crate::store::error::StoreResult;

const PROJECT: &str = "SELECT p.*, (SELECT json_group_array(s.tool_server_id \
     ORDER BY s.tool_server_id) FROM project_tool_servers s WHERE s.project_id = p.id) \
     AS \"tool_server_ids [json]\" FROM projects p";

/// Adds the project's tool servers, except those that are gone.
fn insert_servers(db: &Db<'_>, row: &ProjectRow) -> StoreResult<()> {
    db.execute(
        "INSERT INTO project_tool_servers (project_id, tool_server_id) \
         SELECT ?1, id FROM tool_servers WHERE id IN (SELECT value FROM json_each(?2))",
        [row.id.to_string(), list(&row.tool_server_ids)],
    )?;
    Ok(())
}

fn insert(db: &Db<'_>, row: &ProjectRow) -> StoreResult<()> {
    db.insert("projects", &fields(row)?)?;
    insert_servers(db, row)
}

#[async_trait]
impl ProjectRepository for Store {
    async fn list(&self, _user: UserId, query: ProjectQuery) -> DomainResult<Vec<Project>> {
        let rows: Vec<ProjectRow> = self
            .read("device.projects.list.failed", move |db| {
                let sql = format!(
                    "{PROJECT} WHERE (?1 IS NULL OR p.pinned = ?1) \
                     ORDER BY p.updated_at DESC, p.id DESC LIMIT ?2"
                );
                let limit = query.limit.map_or(-1, i64::from);
                db.all(&sql, params![query.pinned, limit])
            })
            .await?;
        rows.into_iter().map(Project::try_from).collect()
    }

    async fn get(&self, _user: UserId, id: ProjectId) -> DomainResult<Option<Project>> {
        let row: Option<ProjectRow> = self
            .read("device.projects.get.failed", move |db| {
                db.one(&format!("{PROJECT} WHERE p.id = ?1"), [id.to_string()])
            })
            .await?;
        row.map(Project::try_from).transpose()
    }

    async fn insert(&self, project: &Project) -> DomainResult<()> {
        let row = ProjectRow::from(project);
        self.write("device.projects.insert.failed", move |db| insert(db, &row))
            .await
    }

    async fn update(&self, project: &Project) -> DomainResult<()> {
        let row = ProjectRow::from(project);
        self.write("device.projects.update.failed", move |db| {
            let columns = [
                "updated_at",
                "default_model_id",
                "pinned",
                "name",
                "icon",
                "instructions",
                "reasoning",
                "builtin_tools",
            ];
            if db.update("projects", "id", &fields(&row)?, &columns)? {
                let sql = "DELETE FROM project_tool_servers WHERE project_id = ?1";
                db.execute(sql, [row.id.to_string()])?;
                insert_servers(db, &row)?;
            }
            Ok(())
        })
        .await
    }

    async fn delete(&self, _user: UserId, id: ProjectId) -> DomainResult<bool> {
        self.write("device.projects.delete.failed", move |db| {
            let sql = "DELETE FROM projects WHERE id = ?1";
            Ok(db.execute(sql, [id.to_string()])? > 0)
        })
        .await
    }

    async fn insert_with_chat(
        &self,
        project: &Project,
        chat: ChatId,
        attachments: &[FileId],
    ) -> DomainResult<bool> {
        let (row, attachments) = (ProjectRow::from(project), list(attachments));
        self.write("device.projects.save-chat.failed", move |db| {
            let (chat, id) = (chat.to_string(), row.id.to_string());
            let sql = "SELECT EXISTS (SELECT 1 FROM chats WHERE id = ?1 AND project_id IS NULL)";
            let is_standalone: Option<bool> = db.value(sql, [&chat])?;
            if is_standalone != Some(true) {
                return Ok(false);
            }
            insert(db, &row)?;
            db.execute(
                "UPDATE chats SET project_id = ?2, instructions = '' WHERE id = ?1",
                [&chat, &id],
            )?;
            db.execute("DELETE FROM chat_tool_servers WHERE chat_id = ?1", [&chat])?;
            db.execute(
                "UPDATE files SET project_id = ?2, chat_id = NULL WHERE chat_id = ?1 \
                 AND id IN (SELECT value FROM json_each(?3))",
                [&chat, &id, &attachments],
            )?;
            Ok(true)
        })
        .await
    }
}
