//! The code of the Zed extension: it starts `rim lsp`, the language server.

use zed_extension_api::{self as zed, settings::LspSettings, LanguageServerId, Result};

struct Rustim;

impl zed::Extension for Rustim {
    fn new() -> Self {
        Rustim
    }

    /// `rim lsp`, with the `rim` the settings name
    /// (`"lsp": { "rim": { "binary": { "path": "..." } } }`), or else the
    /// one on the PATH of the project's shell.
    fn language_server_command(&mut self, id: &LanguageServerId, worktree: &zed::Worktree) -> Result<zed::Command> {
        let binary = LspSettings::for_worktree(id.as_ref(), worktree).ok().and_then(|settings| settings.binary);
        let path = binary.as_ref().and_then(|b| b.path.clone()).or_else(|| worktree.which("rim"));
        let Some(command) = path else {
            return Err("rim is not on the PATH: install it (`cargo install rustim-cli`), or set lsp.rim.binary.path in the settings".into());
        };
        let mut env = worktree.shell_env();
        if let Some(more) = binary.as_ref().and_then(|b| b.env.clone()) {
            env.extend(more);
        }
        let args = binary.and_then(|b| b.arguments).unwrap_or_else(|| vec!["lsp".into()]);
        Ok(zed::Command { command, args, env })
    }
}

zed::register_extension!(Rustim);
