mod app;
mod features;
mod shared;

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match app::cli::run().await {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("sizecheck: {error:#}");
            2.into()
        }
    }
}
