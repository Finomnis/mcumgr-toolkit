use indicatif::{MultiProgress, ProgressBar, ProgressFinish, ProgressStyle};

use crate::args::CommonArgs;

/// Prints a progress message as a single line of JSON to stderr
pub fn print_json_progress(step: Option<String>, progress: Option<(u64, u64)>) {
    let mut message = serde_json::json!({ "type": "progress" });
    if let Some(step) = step {
        message["step"] = step.into();
    }
    if let Some((current, total)) = progress {
        message["current"] = current.into();
        message["total"] = total.into();
    }
    eprintln!("{message}");
}

pub fn with_progress_bar<T>(
    multiprogress: &MultiProgress,
    args: &CommonArgs,
    message: Option<&str>,
    action: impl FnOnce(Option<&mut dyn FnMut(u64, u64) -> bool>) -> T,
) -> T {
    if args.json_progress && !args.quiet {
        let mut callback = |current: u64, total: u64| {
            print_json_progress(None, Some((current, total)));
            true
        };
        return action(Some(&mut callback));
    }

    if !args.quiet {
        let mut progress = None;

        let mut callback = |current, total| {
            let progress = progress.get_or_insert_with(|| {
                let progress = multiprogress.add(ProgressBar::new(total)).with_finish(ProgressFinish::AndClear);

                if let Some(message) = &message {
                    progress.set_message(message.to_string());
                }

                progress.set_style(
                ProgressStyle::with_template(
                    "{msg} {wide_bar} {decimal_bytes:>9} / {decimal_total_bytes:9} ({decimal_bytes_per_sec:9})",
                )
                .unwrap());

                progress
            });

            progress.set_length(total);
            progress.set_position(current);
            true
        };

        let result = action(Some(&mut callback));

        if let Some(progress) = progress {
            progress.finish_and_clear();
            multiprogress.remove(&progress);
        }

        result
    } else {
        action(None)
    }
}
