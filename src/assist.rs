//! Completion and hover, answered by the language server.
use crate::editor::Editor;
use anyhow::Result;
use gpui::{App, Context, Entity, SharedString, Task, WeakEntity, Window};
use gpui_component::input::{
    CodeActionProvider, CompletionProvider, EditorState, HoverProvider, Rope, RopeExt,
};
use serde_json::Value;

use std::{path::PathBuf, rc::Rc, time::Duration};

#[derive(Clone)]
struct Server {
    editor: WeakEntity<Editor>,
    file: PathBuf,
}

impl Server {
    fn ask(&self, method: &'static str, text: &Rope, offset: usize, cx: &mut App) -> Task<Value> {
        let at = text.offset_to_position(offset);
        let contents = text.to_string();
        let answer = self.editor.update(cx, |editor, _| {
            editor
                .lsp
                .sync(&editor.ui.root, &self.file, &contents)
                .ok()?;
            editor
                .lsp
                .request(&editor.ui.root, &self.file, method, at.line, at.character)
        });
        cx.background_executor().spawn(async move {
            answer
                .ok()
                .flatten()
                .and_then(|a| a.recv_timeout(Duration::from_secs(3)).ok())
                .unwrap_or_default()
        })
    }
}

impl CompletionProvider for Server {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: lsp_types::CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<lsp_types::CompletionResponse>> {
        let answer = self.ask("textDocument/completion", text, offset, cx);
        let source = text.to_string();
        let prefix: String = source
            .get(..offset)
            .unwrap_or_default()
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let range = serde_json::json!({"start": text.offset_to_position(offset - prefix.len()), "end": text.offset_to_position(offset)});
        let language = crate::editor::language_of(&self.file);
        let (editor, file) = (self.editor.clone(), self.file.clone());
        cx.spawn(async move |cx| {
            let mut reply = answer.await;
            let list = if reply.is_array() { reply.as_array_mut() } else { reply.get_mut("items").and_then(Value::as_array_mut) };
            let mut list = list.map(std::mem::take).unwrap_or_default();
            let typed = prefix.to_lowercase();
            let name = |item: &Value| item["filterText"].as_str().or(item["label"].as_str()).unwrap_or_default().to_lowercase();
            list.retain(|item| name(item).contains(&typed));
            list.sort_by_cached_key(|item| (!name(item).starts_with(&typed), item["sortText"].as_str().or(item["label"].as_str()).unwrap_or_default().to_string()));
            list.truncate(100);
            if list.is_empty() && !prefix.is_empty() {
                list = words(&source, language, &prefix).into_iter()
                    .map(|word| serde_json::json!({"label": word, "textEdit": {"range": range, "newText": word}}))
                    .collect();
            }
            let waiting = editor.update(cx, |editor, _| {
                list.iter().enumerate()
                    .filter(|(_, item)| !item["data"].is_null() && item["additionalTextEdits"].is_null())
                    .take(40)
                    .filter_map(|(i, item)| Some((i, editor.lsp.resolve(&editor.ui.root, &file, item)?)))
                    .collect::<Vec<_>>()
            }).unwrap_or_default();
            let resolved = cx.background_executor().spawn(async move {
                let deadline = std::time::Instant::now() + Duration::from_millis(600);
                waiting.into_iter().filter_map(|(i, r)| Some((i, r.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).ok()?))).collect::<Vec<_>>()
            }).await;
            for (i, item) in resolved {
                list[i]["additionalTextEdits"] = item["additionalTextEdits"].clone();
            }
            Ok(serde_json::from_value(Value::Array(list)).unwrap_or_else(|_| lsp_types::CompletionResponse::Array(Vec::new())))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || "_.:>".contains(c))
    }
}

impl HoverProvider for Server {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<lsp_types::Hover>>> {
        let answer = self.ask("textDocument/hover", text, offset, cx);
        let (editor, anchor) = (self.editor.clone(), window.mouse_position());
        let at = text.offset_to_position(offset);
        cx.spawn(async move |cx| {
            let reply = answer.await;
            let shown = editor.update(cx, |editor, cx| {
                if !editor.config.hover_button {
                    return false;
                }
                let contents = &reply["contents"];
                let body = contents["value"]
                    .as_str()
                    .or(contents.as_str())
                    .unwrap_or_default();
                editor.show_hover(
                    (!body.is_empty()).then(|| (body.to_string(), at, anchor)),
                    cx,
                );
                true
            });
            Ok(if shown.unwrap_or(false) {
                None
            } else {
                serde_json::from_value(reply).ok()
            })
        })
    }
}

fn words(source: &str, language: &str, prefix: &str) -> Vec<String> {
    let keywords = match language {
        "rust" => {
            "as async await break const continue crate else enum false for impl let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while String Vec Option Result"
        }
        "python" => {
            "and async await break class continue def elif else except False finally for from global if import in is lambda None not or pass raise return True try while with yield print range len"
        }
        "c" | "cpp" => {
            "auto break case char class const continue default double else enum float for if include int long namespace return short signed sizeof static struct switch template typedef union unsigned void while"
        }
        "bash" => {
            "case do done elif else esac fi for function if in local return then until while echo export"
        }
        _ => "true false null",
    };
    let found: std::collections::BTreeSet<&str> = source
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .chain(keywords.split(' '))
        .filter(|w| w.len() > prefix.len() && w.starts_with(prefix))
        .collect();
    found.into_iter().take(30).map(str::to_string).collect()
}

pub fn attach(state: &Entity<EditorState>, file: PathBuf, cx: &mut Context<Editor>) {
    let server = Rc::new(Server {
        editor: cx.weak_entity(),
        file: std::path::absolute(&file).unwrap_or(file),
    });
    state.update(cx, |state, _| {
        state.lsp_mut().completion_provider = Some(server.clone());
        state.lsp_mut().hover_provider = Some(server.clone());
        state.lsp_mut().code_action_providers = vec![server];
    });
}

impl CodeActionProvider for Server {
    fn id(&self) -> SharedString {
        "lsp".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<lsp_types::CodeAction>>> {
        let text = state.read(cx).text().clone();
        let (start, end) = (
            text.offset_to_position(range.start),
            text.offset_to_position(range.end),
        );
        let answer = self.editor.update(cx, |editor, _| {
            editor.lsp.code_actions(
                &editor.ui.root,
                &self.file,
                (start.line, start.character),
                (end.line, end.character),
            )
        });
        cx.background_executor().spawn(async move {
            let reply = answer
                .ok()
                .flatten()
                .and_then(|a| a.recv_timeout(Duration::from_secs(5)).ok())
                .unwrap_or_default();
            Ok(reply
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| !a["edit"].is_null())
                .filter_map(|a| serde_json::from_value(a.clone()).ok())
                .collect())
        })
    }

    fn perform_code_action(
        &self,
        state: Entity<EditorState>,
        action: lsp_types::CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let edit = serde_json::to_value(action.edit).unwrap_or_default();
        let here = crate::lsp::uri(&self.file);
        let mapped = edit["changes"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(uri, edits)| (uri.clone(), edits.clone()));
        let listed = edit["documentChanges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some((
                    c["textDocument"]["uri"].as_str()?.to_string(),
                    c["edits"].clone(),
                ))
            });
        for (uri, edits) in mapped.chain(listed) {
            let Ok(edits) = serde_json::from_value::<Vec<lsp_types::TextEdit>>(edits) else {
                continue;
            };
            if uri == here {
                state.update(cx, |s, cx| s.apply_lsp_edits(&edits, window, cx));
            } else if let Some(path) = crate::lsp::path_of(&uri) {
                let _ = self.editor.update(cx, |editor, cx| {
                    editor.open_then(path, window, cx, move |state, window, cx| {
                        state.update(cx, |s, cx| s.apply_lsp_edits(&edits, window, cx));
                    })
                });
            }
        }
        Task::ready(Ok(()))
    }
}
