//! Native deletion with no permanent-delete fallback.
use std::{io, path::PathBuf};

#[cfg(windows)]
pub fn recycle_library_paths(paths: &[PathBuf]) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, IBindCtx,
            },
            UI::Shell::{
                FOF_NOERRORUI, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE,
                FileOperation, IFileOperation, IFileOperationProgressSink, IShellItem,
                SHCreateItemFromParsingName,
            },
        },
        core::PCWSTR,
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: The guard is created only after successful initialization.
            unsafe { CoUninitialize() }
        }
    }

    // SAFETY: The COM objects are created, used and released in the same apartment.
    // Every shell path is absolute and backed by a live, terminated UTF-16 buffer.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(io::Error::other)?;
        let _apartment = Apartment;
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
                .map_err(io::Error::other)?;
        operation
            .SetOperationFlags(
                FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOF_NOERRORUI | FOFX_EARLYFAILURE,
            )
            .map_err(io::Error::other)?;
        for path in paths {
            let path = std::path::absolute(path)?;
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            let item: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>)
                    .map_err(io::Error::other)?;
            operation
                .DeleteItem(&item, None::<&IFileOperationProgressSink>)
                .map_err(io::Error::other)?;
        }
        operation.PerformOperations().map_err(io::Error::other)?;
        if operation
            .GetAnyOperationsAborted()
            .map_err(io::Error::other)?
            .as_bool()
        {
            return Err(io::Error::other(
                "The Recycle Bin operation was cancelled or incomplete",
            ));
        }
    }
    if paths.iter().any(|path| path.exists()) {
        return Err(io::Error::other(
            "One or more items could not be moved to the Recycle Bin",
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn recycle_library_paths(_paths: &[PathBuf]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows Recycle Bin is unavailable",
    ))
}
