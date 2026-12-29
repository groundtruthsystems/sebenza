//! Google Cloud Storage client requirements for the remote diagram space
//! (track `remote_diagram_storage_20261228`).
//!
//! The lock design holds only if every write carries the generation and
//! metageneration it was based on, and is sent once: a resent write could
//! land after a force unlock. These tests pin both to the client library.

#[cfg(test)]
mod tests {
    use google_cloud_auth::credentials::anonymous;
    use google_cloud_gax::options::{RequestOptions, RequestOptionsBuilder};
    use google_cloud_gax::response::Response;
    use google_cloud_gax::retry_policy::{AlwaysRetry, NeverRetry, RetryPolicyArg, RetryPolicyExt};
    use google_cloud_storage::client::{Storage, StorageControl};
    use google_cloud_storage::model::{DeleteObjectRequest, Object, UpdateObjectRequest};
    use google_cloud_storage::{Result, stub};
    use google_cloud_wkt::FieldMask;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const BUCKET: &str = "projects/_/buckets/synthetic-bucket";
    const NAME: &str = "diagrams/01K0000000000000000000000A.json";

    #[derive(Debug, Clone, Default)]
    struct Recorder {
        updates: Arc<Mutex<Vec<(UpdateObjectRequest, RequestOptions)>>>,
        deletes: Arc<Mutex<Vec<(DeleteObjectRequest, RequestOptions)>>>,
    }

    impl stub::StorageControl for Recorder {
        async fn update_object(
            &self,
            req: UpdateObjectRequest,
            options: RequestOptions,
        ) -> Result<Response<Object>> {
            let object = req.object.clone().unwrap_or_default();
            self.updates.lock().unwrap().push((req, options));
            Ok(Response::from(object))
        }

        async fn delete_object(
            &self,
            req: DeleteObjectRequest,
            options: RequestOptions,
        ) -> Result<Response<()>> {
            self.deletes.lock().unwrap().push((req, options));
            Ok(Response::from(()))
        }
    }

    fn never_retries(options: &RequestOptions) -> bool {
        format!("{:?}", options.retry_policy()).contains("NeverRetry")
    }

    #[tokio::test]
    async fn metadata_updates_and_deletes_carry_both_preconditions_and_never_retry() {
        let recorder = Recorder::default();
        let client = StorageControl::from_stub(recorder.clone());
        client
            .update_object()
            .set_object(Object::new().set_bucket(BUCKET).set_name(NAME))
            .set_update_mask(FieldMask::default().set_paths(["metadata"]))
            .set_if_generation_match(7)
            .set_if_metageneration_match(3)
            .with_retry_policy(NeverRetry)
            .send()
            .await
            .unwrap();
        client
            .delete_object()
            .set_bucket(BUCKET)
            .set_object(NAME)
            .set_if_generation_match(7)
            .set_if_metageneration_match(3)
            .with_retry_policy(NeverRetry)
            .send()
            .await
            .unwrap();

        let updates = recorder.updates.lock().unwrap();
        let (update, options) = &updates[0];
        assert_eq!(update.if_generation_match, Some(7));
        assert_eq!(update.if_metageneration_match, Some(3));
        assert!(never_retries(options));
        let deletes = recorder.deletes.lock().unwrap();
        let (delete, options) = &deletes[0];
        assert_eq!(delete.if_generation_match, Some(7));
        assert_eq!(delete.if_metageneration_match, Some(3));
        assert!(never_retries(options));
    }

    /// A loopback server that answers every request with 503 and keeps the
    /// request lines it saw.
    struct Unavailable {
        endpoint: String,
        seen: Arc<Mutex<Vec<String>>>,
        count: Arc<AtomicUsize>,
    }

    impl Unavailable {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::new()));
            let count = Arc::new(AtomicUsize::new(0));
            let (lines, requests) = (seen.clone(), count.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    requests.fetch_add(1, Ordering::SeqCst);
                    lines.lock().unwrap().push(refuse(stream));
                }
            });
            Self {
                endpoint,
                seen,
                count,
            }
        }
    }

    fn refuse(mut stream: TcpStream) -> String {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stream.read(&mut chunk) {
            if n == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..n]);
        }
        let _ = stream.write_all(
            b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        );
        let text = String::from_utf8_lossy(&request);
        text.lines().next().unwrap_or_default().to_string()
    }

    async fn upload(server: &Unavailable, retries: impl Into<RetryPolicyArg>) {
        let client = Storage::builder()
            .with_endpoint(server.endpoint.clone())
            .with_credentials(anonymous::Builder::new().build())
            .build()
            .await
            .unwrap();
        client
            .write_object(BUCKET, NAME, "synthetic")
            .set_if_generation_match(7)
            .set_if_metageneration_match(3)
            .with_resumable_upload_threshold(usize::MAX)
            .with_retry_policy(retries)
            .send_unbuffered()
            .await
            .expect_err("the server refuses every upload");
    }

    #[tokio::test]
    async fn an_upload_carries_both_preconditions_and_is_sent_once() {
        let server = Unavailable::start();
        upload(&server, NeverRetry).await;
        assert_eq!(server.count.load(Ordering::SeqCst), 1);
        let line = server.seen.lock().unwrap()[0].clone();
        assert!(line.contains("ifGenerationMatch=7"), "{line}");
        assert!(line.contains("ifMetagenerationMatch=3"), "{line}");
        assert!(line.contains("uploadType=multipart"), "{line}");
    }

    /// Shows the count above would notice a resent upload.
    #[tokio::test]
    async fn an_upload_allowed_to_retry_is_sent_again() {
        let server = Unavailable::start();
        upload(&server, AlwaysRetry.with_attempt_limit(2)).await;
        assert_eq!(server.count.load(Ordering::SeqCst), 2);
    }
}
