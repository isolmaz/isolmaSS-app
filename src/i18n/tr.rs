//! Turkish interface strings, keyed by the English source text.

pub(super) const TABLE: &[(&str, &str)] = &[
    (
        " You may lack Workers access in the chosen account, or the app's OAuth client may be private to its own account; try another account.",
        " Seçilen hesapta Workers yetkiniz olmayabilir ya da uygulamanın OAuth istemcisi yalnızca kendi hesabına açık (private) olabilir; başka bir hesap seçmeyi deneyin.",
    ),
    (" · password", " · şifreli"),
    (
        "%LOCALAPPDATA% is unavailable; the upload keys cannot be protected.",
        "%LOCALAPPDATA% kullanılamıyor; yükleme anahtarları korunamaz.",
    ),
    (
        "'{}' is unavailable: {}\nKeep the previous shortcut '{}'? If you choose No, you can capture from the tray until you record a new shortcut.",
        "'{}' kullanılamıyor: {}\nÖnceki '{}' kısayolu korunsun mu? Hayır seçerseniz yeni bir kısayol atayana kadar bildirim alanındaki simgeden yakalayabilirsiniz.",
    ),
    ("1 second", "1 saniye"),
    (
        "1 · Grant permission in Cloudflare",
        "1 · Cloudflare hesabında izin verin",
    ),
    ("2 · Choose the account", "2 · Kurulacak hesabı seçin"),
    ("3 seconds", "3 saniye"),
    ("5 seconds", "5 saniye"),
    (
        "A Worker update is available. Press Update Worker.",
        "Worker güncellemesi hazır. “Worker'ı güncelle” düğmesine basın.",
    ),
    (
        "Access to the Cloudflare Workers subdomain was denied.",
        "Cloudflare Workers alt alan adına erişim reddedildi.",
    ),
    (
        "An update is already downloading or installing.",
        "Bir güncelleme zaten indiriliyor veya kuruluyor.",
    ),
    (
        "An update is already in progress…",
        "Güncelleme işlemi zaten sürüyor…",
    ),
    (
        "Another isolmaSS instance is still running.",
        "Başka bir isolmaSS örneği hâlâ çalışıyor.",
    ),
    (
        "Another process is updating isolmaSS settings; retry saving.",
        "Başka bir işlem isolmaSS ayarlarını güncelliyor; yeniden kaydetmeyi deneyin.",
    ),
    ("Arrow", "Ok"),
    ("At the limit", "Sınıra ulaşınca"),
    ("Black", "Siyah"),
    ("Blue", "Mavi"),
    ("Blur", "Bulanıklaştır"),
    (
        "Blur (not secure redaction)",
        "Bulanıklaştır (güvenli gizleme değildir)",
    ),
    ("Browse…", "Gözat…"),
    ("Cancel", "İptal"),
    (
        "Cancelling the Cloudflare sign-in…",
        "Cloudflare giriş isteği iptal ediliyor…",
    ),
    (
        "Cannot reach the Cloudflare server: {}",
        "Cloudflare sunucusuna ulaşılamıyor: {}",
    ),
    ("Capture &last region", "&Son bölgeyi yakala"),
    ("Capture failed", "Yakalama başarısız"),
    ("Capture not started", "Yakalama başlatılmadı"),
    ("Capture shortcut changed", "Yakalama kısayolu değişti"),
    ("Capture timer", "Yakalama sayacı"),
    (
        "Capturing in {} s. Press Esc to cancel.",
        "{} saniye sonra yakalanacak. İptal için Esc tuşuna basın.",
    ),
    (
        "Check for updates automatically",
        "Güncellemeleri otomatik denetle",
    ),
    ("Check now", "Şimdi denetle"),
    (
        "Check the error message in the app.",
        "Uygulamadaki hata iletisini kontrol edin.",
    ),
    (
        "Checking for the latest signed release…",
        "En yeni imzalı sürüm denetleniyor…",
    ),
    ("Checking for updates", "Güncellemeler denetleniyor"),
    (
        "Choose an account; a new Worker is created only in the account you choose.",
        "Hesabı seçin; yalnızca seçilen hesabınızda yeni Worker oluşturulur.",
    ),
    ("Choose an account.", "Bir hesap seçin."),
    (
        "Choose the screenshots folder",
        "Ekran görüntüsü klasörünü seçin",
    ),
    (
        "Choose what happens at the limit.",
        "Sınıra ulaşıldığında ne olacağını seçin.",
    ),
    (
        "Clipboard text exceeded 32768 bytes and was truncated.",
        "Pano metni 32768 baytı aştı ve kısaltıldı.",
    ),
    (
        "Clipboard text is empty or contains NUL.",
        "Pano metni boş ya da NUL karakteri içeriyor.",
    ),
    (
        "Clipboard text memory is unavailable.",
        "Pano metni için bellek ayrılamadı.",
    ),
    ("Close", "Kapat"),
    ("Close after an action", "İşlemden sonra kapat"),
    (
        "Close the open isolmaSS window first, then capture again.",
        "Önce açık isolmaSS penceresini kapatın, sonra yeniden yakalayın.",
    ),
    (
        "Cloudflare API HTTP {}: invalid JSON.",
        "Cloudflare API HTTP {}: geçersiz JSON.",
    ),
    ("Cloudflare account", "Cloudflare hesabı"),
    (
        "Cloudflare callback did not match this request.",
        "Cloudflare geri çağırması bu istekle eşleşmiyor.",
    ),
    (
        "Cloudflare callback host does not match.",
        "Cloudflare geri çağırma sunucusu eşleşmiyor.",
    ),
    (
        "Cloudflare could not provide a free workers.dev subdomain; try again.",
        "Cloudflare kullanılabilir bir workers.dev alt alan adı veremedi; tekrar deneyin.",
    ),
    (
        "Cloudflare did not respond: {}",
        "Cloudflare yanıt vermedi: {}",
    ),
    (
        "Cloudflare did not return a request identifier.",
        "Cloudflare istek kimliği döndürmedi.",
    ),
    (
        "Cloudflare did not return a response.",
        "Cloudflare yanıt döndürmedi.",
    ),
    (
        "Cloudflare did not return an authorization code.",
        "Cloudflare yetkilendirme kodu döndürmedi.",
    ),
    (
        "Cloudflare field is too long.",
        "Cloudflare alanı çok uzun.",
    ),
    (
        "Cloudflare field not found.",
        "Cloudflare alanı bulunamadı.",
    ),
    ("Cloudflare is ready", "Cloudflare hazır"),
    (
        "Cloudflare permission was not granted; nothing was connected.",
        "Cloudflare izni verilmedi; bağlantı kurulmadı.",
    ),
    (
        "Cloudflare rejected the Worker upload ({}).",
        "Cloudflare Worker yüklemesini reddetti ({}).",
    ),
    (
        "Cloudflare returned a link that does not belong to this installation.",
        "Cloudflare bu kuruluma ait olmayan bir bağlantı döndürdü.",
    ),
    (
        "Cloudflare returned an invalid OAuth response.",
        "Cloudflare geçersiz OAuth yanıtı verdi.",
    ),
    (
        "Cloudflare returned an invalid Workers subdomain.",
        "Cloudflare geçersiz Workers alt alan adı döndürdü.",
    ),
    (
        "Cloudflare returned an invalid access token.",
        "Cloudflare geçersiz erişim belirteci verdi.",
    ),
    (
        "Cloudflare returned an invalid authorization code.",
        "Cloudflare geçersiz bir yetkilendirme kodu döndürdü.",
    ),
    (
        "Cloudflare returned an invalid upload response.",
        "Cloudflare geçersiz bir yükleme yanıtı döndürdü.",
    ),
    (
        "Cloudflare sent an invalid response (HTTP {}).",
        "Cloudflare geçersiz yanıt gönderdi (HTTP {}).",
    ),
    ("Cloudflare settings", "Cloudflare ayarları"),
    (
        "Cloudflare setup is not complete: {}",
        "Cloudflare kurulumu tamamlanmamış: {}",
    ),
    (
        "Cloudflare setup was cancelled.",
        "Cloudflare kurulumu iptal edildi.",
    ),
    ("Color", "Renk"),
    ("Command menu failed", "Komut menüsü başarısız"),
    ("Commands", "Komutlar"),
    (
        "Connect Cloudflare in Settings > Sharing before uploading.",
        "Yüklemeden önce Ayarlar > Paylaşım bölümünden Cloudflare bağlantısını kurun.",
    ),
    ("Connect to Cloudflare…", "Cloudflare'e bağlan…"),
    ("Connected", "Bağlı"),
    (
        "Connected · No images uploaded yet.",
        "Bağlı · Henüz yüklenmiş görsel yok.",
    ),
    (
        "Connected · Statistics are up to date.",
        "Bağlı · Güncel istatistikler alındı.",
    ),
    ("Connected · {}", "Bağlı · {}"),
    (
        "Connected. The screenshot is uploading now.",
        "Bağlantı kuruldu. Ekran görüntüsü şimdi yükleniyor.",
    ),
    (
        "Connected. You can now use Upload.",
        "Bağlantı kuruldu. Artık “Yükle” düğmesini kullanabilirsiniz.",
    ),
    (
        "An image and its link are deleted after {} days, or earlier once {} newer images are uploaded. You can change both in Cloudflare › Limits.",
        "Bir görsel, bağlantısıyla birlikte {} gün sonra silinir; ondan sonra {} yeni görsel yüklenirse daha erken silinir. Her ikisini de Cloudflare › Sınırlar bölümünden değiştirebilirsiniz.",
    ),
    ("Connecting", "Bağlanıyor"),
    ("Connection", "Bağlantı"),
    ("Continue with Cloudflare", "Cloudflare ile devam et"),
    ("Copied {}", "{} kopyalandı"),
    ("Copy", "Kopyala"),
    ("Copy failed", "Kopyalama başarısız"),
    ("Copy link", "Bağlantıyı kopyala"),
    ("Copy text", "Metni kopyala"),
    ("Copy to clipboard", "Panoya kopyala"),
    (
        "Could not activate the Cloudflare keys: {}",
        "Cloudflare anahtarları etkinleştirilemedi: {}",
    ),
    (
        "Could not change the Windows setting",
        "Windows ayarı değiştirilemedi",
    ),
    (
        "Could not check existing Worker names (HTTP {}).",
        "Mevcut Worker adları denetlenemedi (HTTP {}).",
    ),
    (
        "Could not check for updates. Try again.",
        "Güncellemeler denetlenemedi. Yeniden deneyin.",
    ),
    (
        "Could not check the Cloudflare Workers subdomain ({}).{}",
        "Cloudflare Workers alt alan adı denetlenemedi ({}).{}",
    ),
    (
        "Could not close the editor: {}",
        "Düzenleyici kapatılamadı: {}",
    ),
    ("Could not connect", "Bağlantı kurulamadı"),
    (
        "Could not connect to {}: {}",
        "{} adresine bağlanılamadı: {}",
    ),
    (
        "Could not create the Cloudflare request: {}",
        "Cloudflare isteği oluşturulamadı: {}",
    ),
    (
        "Could not create the HTTPS request: {}",
        "HTTPS isteği oluşturulamadı: {}",
    ),
    (
        "Could not create the key folder: {}",
        "Anahtar klasörü oluşturulamadı: {}",
    ),
    (
        "Could not create the screenshot folder '{}': {}",
        "'{}' ekran görüntüsü klasörü oluşturulamadı: {}",
    ),
    (
        "Could not create the update folder: {}",
        "Güncelleme klasörü oluşturulamadı: {}",
    ),
    (
        "Could not delete the credentials",
        "Kimlik bilgileri silinemedi",
    ),
    (
        "Could not delete the protected keys: {}",
        "Korumalı anahtarlar silinemedi: {}",
    ),
    (
        "Could not determine this connection's Worker name.",
        "Bu bağlantının Worker adı belirlenemedi.",
    ),
    (
        "Could not disable Cloudflare redirects: {}",
        "Cloudflare yönlendirmeleri kapatılamadı: {}",
    ),
    (
        "Could not disable startup (registry error {}).",
        "Windows ile başlatma kapatılamadı (kayıt defteri hatası {}).",
    ),
    (
        "Could not enable startup (registry error {}).",
        "Windows ile başlatma açılamadı (kayıt defteri hatası {}).",
    ),
    (
        "Could not enforce the HTTPS redirect policy: {}",
        "HTTPS yönlendirme kuralı uygulanamadı: {}",
    ),
    (
        "Could not finalize the screenshot: {}",
        "Ekran görüntüsü tamamlanamadı: {}",
    ),
    (
        "Could not finalize the staged update: {}",
        "Hazırlanan güncelleme tamamlanamadı: {}",
    ),
    (
        "Could not find the staged installer: {}",
        "Hazırlanan kurulum dosyası bulunamadı: {}",
    ),
    (
        "Could not find the update folder: {}",
        "Güncelleme klasörü bulunamadı: {}",
    ),
    ("Could not install the update", "Güncelleme kurulamadı"),
    (
        "Could not load the pinned update key: {}",
        "Sabitlenmiş güncelleme anahtarı yüklenemedi: {}",
    ),
    ("Could not load the settings: {}", "Ayarlar yüklenemedi: {}"),
    (
        "Could not locate isolmaSS.exe: {}",
        "isolmaSS.exe bulunamadı: {}",
    ),
    (
        "Could not lock the settings for writing: {}",
        "Ayarlar yazmak için kilitlenemedi: {}",
    ),
    (
        "Could not open Cloudflare setup",
        "Cloudflare kurulumu açılamadı",
    ),
    (
        "Could not open Cloudflare setup: {}",
        "Cloudflare kurulumu açılamadı: {}",
    ),
    ("Could not open Settings", "Ayarlar açılamadı"),
    (
        "Could not open local port 38481 for the Cloudflare callback: {}",
        "Cloudflare geri çağırması için yerel port 38481 açılamadı: {}",
    ),
    (
        "Could not open the Cloudflare sign-in page in the browser.",
        "Cloudflare giriş sayfası tarayıcıda açılamadı.",
    ),
    (
        "Could not open the Windows startup registry key (error {}).",
        "Windows başlangıç kayıt defteri anahtarı açılamadı (hata {}).",
    ),
    ("Could not open the color picker", "Renk seçici açılamadı"),
    ("Could not open the folder", "Klasör açılamadı"),
    ("Could not open the link", "Bağlantı açılamadı"),
    (
        "Could not open the pin window: {}",
        "Sabitleme penceresi açılamadı: {}",
    ),
    (
        "Could not open the save dialog",
        "Kaydet penceresi açılamadı",
    ),
    ("Could not open the screenshot", "Ekran görüntüsü açılamadı"),
    (
        "Could not open the tray menu",
        "Bildirim alanı menüsü açılamadı",
    ),
    (
        "Could not open the update options. Try again.",
        "Güncelleme seçenekleri açılamadı. Yeniden deneyin.",
    ),
    (
        "Could not open the update window",
        "Güncelleme penceresi açılamadı",
    ),
    (
        "Could not prepare the protected keys: {}",
        "Korumalı anahtarlar hazırlanamadı: {}",
    ),
    (
        "Could not prepare the screenshot for pinning: {}",
        "Ekran görüntüsü sabitlemeye hazırlanamadı: {}",
    ),
    (
        "Could not prepare the screenshot for upload: {}",
        "Ekran görüntüsü yüklemeye hazırlanamadı: {}",
    ),
    (
        "Could not reach Cloudflare; check your internet connection: {}",
        "Cloudflare'e ulaşılamadı; internet bağlantınızı denetleyin: {}",
    ),
    (
        "Could not read Cloudflare data: {}",
        "Cloudflare verisi okunamadı: {}",
    ),
    (
        "Could not read the Cloudflare account list.",
        "Cloudflare hesap listesi okunamadı.",
    ),
    (
        "Could not read the Cloudflare response: {}",
        "Cloudflare yanıtı okunamadı: {}",
    ),
    (
        "Could not read the Cloudflare status code: {}",
        "Cloudflare yanıt kodu okunamadı: {}",
    ),
    (
        "Could not read the Cloudflare subdomain.",
        "Cloudflare alt alan adı okunamadı.",
    ),
    (
        "Could not read the existing startup registration.",
        "Mevcut başlangıç kaydı okunamadı.",
    ),
    (
        "Could not read the screenshot file: {}",
        "Ekran görüntüsü dosyası okunamadı: {}",
    ),
    (
        "Could not read the screenshot size: {}",
        "Ekran görüntüsü boyutu okunamadı: {}",
    ),
    (
        "Could not read the update response status: {}",
        "Güncelleme yanıtının durumu okunamadı: {}",
    ),
    (
        "Could not read update data: {}",
        "Güncelleme verisi okunamadı: {}",
    ),
    (
        "Could not receive the Cloudflare sign-in: {}",
        "Cloudflare girişi alınamadı: {}",
    ),
    (
        "Could not receive update data: {}",
        "Güncelleme verisi alınamadı: {}",
    ),
    ("Could not reload settings", "Ayarlar yenilenemedi"),
    (
        "Could not reserve a unique screenshot filename.",
        "Benzersiz bir ekran görüntüsü dosya adı ayrılamadı.",
    ),
    (
        "Could not restore startup registration (error {}).",
        "Başlangıç kaydı geri yüklenemedi (hata {}).",
    ),
    ("Could not restore the shortcut", "Kısayol geri yüklenemedi"),
    ("Could not save preferences", "Tercihler kaydedilemedi"),
    ("Could not save settings", "Ayarlar kaydedilemedi"),
    (
        "Could not save the previous shortcut: {}",
        "Önceki kısayol kaydedilemedi: {}",
    ),
    (
        "Could not save the protected keys: {}",
        "Korumalı anahtarlar kaydedilemedi: {}",
    ),
    ("Could not save the setup", "Kurulum kaydedilemedi"),
    (
        "Could not send data to Cloudflare: {}",
        "Cloudflare'e veri gönderilemedi: {}",
    ),
    (
        "Could not send the screenshot: {}",
        "Ekran görüntüsü gönderilemedi: {}",
    ),
    (
        "Could not set Cloudflare request timeouts: {}",
        "Cloudflare istek süreleri ayarlanamadı: {}",
    ),
    (
        "Could not set update timeouts: {}",
        "Güncelleme zaman aşımları ayarlanamadı: {}",
    ),
    ("Could not skip this version", "Bu sürüm atlanamadı"),
    (
        "Could not stage the update: {}",
        "Güncelleme hazırlanamadı: {}",
    ),
    ("Could not start WinHTTP: {}", "WinHTTP başlatılamadı: {}"),
    (
        "Could not start the Cloudflare OAuth session (HTTP {}).",
        "Cloudflare OAuth oturumu açılamadı (HTTP {}).",
    ),
    (
        "Could not start the Cloudflare request: {}",
        "Cloudflare isteği başlatılamadı: {}",
    ),
    (
        "Could not start the capture timer.",
        "Yakalama sayacı başlatılamadı.",
    ),
    ("Could not start the installer", "Kurulum başlatılamadı"),
    (
        "Could not start the upload: {}",
        "Yükleme başlatılamadı: {}",
    ),
    (
        "Could not update the Worker; see the message for details.",
        "Worker güncellenemedi; ayrıntılar açılan iletide.",
    ),
    (
        "Could not write the staged update: {}",
        "Hazırlanan güncelleme yazılamadı: {}",
    ),
    ("Custom…", "Özel…"),
    ("Daily uploads", "Günlük yükleme"),
    ("Dark", "Koyu"),
    ("Dark grey", "Koyu gri"),
    ("Default color", "Varsayılan renk"),
    ("Delay", "Gecikme"),
    ("Delete", "Sil"),
    ("Delete image", "Görseli sil"),
    ("Deleting image…", "Görsel siliniyor…"),
    ("Disconnect", "Bağlantıyı kaldır"),
    (
        "Downloading and verifying the installer…",
        "Kurulum dosyası indiriliyor ve doğrulanıyor…",
    ),
    ("Downloading update", "Güncelleme indiriliyor"),
    (
        "Drag the image into another app",
        "Görseli başka bir uygulamaya sürükleyin",
    ),
    ("Duplicate OAuth parameter.", "Yinelenen OAuth parametresi."),
    ("Editor", "Düzenleyici"),
    ("Ellipse", "Elips"),
    (
        "“{}” must be a whole number from {} to {}.",
        "“{}”, {} ile {} arasında bir tam sayı olmalıdır.",
    ),
    (
        "Enter a value from 1 to 64 pixels.",
        "1 ile 64 piksel arasında bir değer girin.",
    ),
    (
        "Finish the open capture to install.",
        "Kurulum için açık yakalama işlemini tamamlayın.",
    ),
    ("Folder", "Klasör"),
    ("Format", "Biçim"),
    ("Frame", "Çerçeve"),
    ("General", "Genel"),
    ("Green", "Yeşil"),
    ("Grey", "Gri"),
    ("HTTP {}, code {}", "HTTP {}, kod {}"),
    ("HTTP {}, code {}: {}", "HTTP {}, kod {}: {}"),
    ("Hide more tools", "Diğer araçları gizle"),
    ("Highlighter", "Vurgulayıcı"),
    ("History", "Geçmiş"),
    (
        "Shortcut thread exited unexpectedly",
        "Kısayol iş parçacığı beklenmedik şekilde sonlandı",
    ),
    ("Image deleted.", "Görsel silindi."),
    ("Image password", "Görsel şifresi"),
    (
        "Image password for new uploads (empty: none)",
        "Yeni yüklemeler için görsel şifresi (boş: şifresiz)",
    ),
    ("Image size (MB)", "Görsel boyutu (MB)"),
    ("Images", "Görseller"),
    (
        "In the browser, authorize the account that holds the Worker; the address, links and images stay.",
        "Tarayıcıda Worker'ın bulunduğu hesaba izin verin; adres, bağlantılar ve görseller aynen kalır.",
    ),
    ("Indigo", "Çivit mavisi"),
    ("Install", "Şimdi kur"),
    ("Continue with this account", "Bu hesapla devam et"),
    (
        "Installing a new Worker in {}; keep this window open…",
        "{} hesabına yeni Worker kuruluyor; pencereyi kapatmayın…",
    ),
    ("Installing update", "Güncelleme kuruluyor"),
    (
        "Invalid Cloudflare API target or access token.",
        "Geçersiz Cloudflare API hedefi veya erişim belirteci.",
    ),
    (
        "Invalid Cloudflare account ID.",
        "Geçersiz Cloudflare hesap kimliği.",
    ),
    (
        "Invalid Cloudflare callback method.",
        "Cloudflare geri çağırma yöntemi geçersiz.",
    ),
    (
        "Invalid Cloudflare callback path.",
        "Cloudflare geri çağırma yolu geçersiz.",
    ),
    (
        "Invalid Cloudflare callback request.",
        "Cloudflare geri çağırma isteği geçersiz.",
    ),
    ("Invalid image password.", "Geçersiz görsel şifresi."),
    ("Invalid limit", "Geçersiz sınır"),
    ("Invalid link.", "Geçersiz bağlantı."),
    (
        "Invalid redirect encoding",
        "Yönlendirme kodlaması geçersiz",
    ),
    (
        "Invalid signed update metadata.",
        "İmzalı güncelleme bilgileri geçersiz.",
    ),
    (
        "Invalid update signature metadata.",
        "Güncelleme imzası bilgileri geçersiz.",
    ),
    ("JPEG quality", "JPEG kalitesi"),
    (
        "Keep isolmaSS ready after a restart?",
        "isolmaSS yeniden başlatmadan sonra da hazır olsun mu?",
    ),
    (
        "Keyboard hook could not be installed: {}",
        "Klavye kancası kurulamadı: {}",
    ),
    (
        "Keyboard hook state could not be initialized: state lock poisoned.",
        "Klavye kancası başlatılamadı: durum kilidi bozuldu.",
    ),
    ("Language", "Dil"),
    ("Later", "Daha sonra"),
    ("Latest images kept", "Saklanan son görsel"),
    ("Light", "Açık"),
    ("Light blue", "Açık mavi"),
    ("Light green", "Açık yeşil"),
    ("Light orange", "Açık turuncu"),
    ("Light purple", "Açık mor"),
    ("Light red", "Açık kırmızı"),
    ("Light yellow", "Açık sarı"),
    ("Limits", "Sınırlar"),
    ("Delete older images?", "Eski görseller silinsin mi?"),
    ("Save and delete", "Kaydet ve sil"),
    (
        "Only the latest {} images are kept. Older images deleted now, with their links: {}.",
        "Yalnızca son {} görsel saklanır. Bağlantılarıyla birlikte şimdi silinecek eski görsel sayısı: {}.",
    ),
    (
        "Images older than 1 day are deleted now, with their links.",
        "1 günden eski görseller bağlantılarıyla birlikte şimdi silinir.",
    ),
    (
        "Images older than {} days are deleted now, with their links.",
        "{} günden eski görseller bağlantılarıyla birlikte şimdi silinir.",
    ),
    ("This cannot be undone.", "Bu işlem geri alınamaz."),
    ("Near or at a limit: {}", "Sınıra yakın veya sınırda: {}"),
    ("uploads", "yükleme"),
    ("views", "görüntüleme"),
    ("storage", "depolama"),
    ("Line", "Çizgi"),
    ("Line width", "Çizgi kalınlığı"),
    (
        "Link copied to the clipboard.",
        "Bağlantı panoya kopyalandı.",
    ),
    (
        "Load the current limits with Refresh first.",
        "Önce “Yenile” düğmesiyle güncel sınırları alın.",
    ),
    (
        "Loading statistics and images…",
        "İstatistikler ve görseller yükleniyor…",
    ),
    ("Loading statistics…", "İstatistikler yükleniyor…"),
    (
        "Looking for emails and phone numbers…",
        "E-posta ve telefon numaraları aranıyor…",
    ),
    (
        "Looking for the latest signed release. You can keep using isolmaSS.",
        "En yeni imzalı sürüm aranıyor. isolmaSS'i kullanmaya devam edebilirsiniz.",
    ),
    (
        "Malformed Cloudflare callback.",
        "Cloudflare geri çağırması bozuk.",
    ),
    ("Manage connection…", "Bağlantıyı yönet…"),
    (
        "Missing Cloudflare callback.",
        "Cloudflare geri çağırması eksik.",
    ),
    ("More tools", "Diğer araçlar"),
    ("No", "Hayır"),
    (
        "No Cloudflare account can be used with this permission.",
        "Cloudflare'de bu izinle kullanılabilen bir hesap bulunamadı.",
    ),
    ("No connection found.", "Bağlantı bulunamadı."),
    (
        "No email addresses or phone numbers found",
        "E-posta adresi veya telefon numarası bulunamadı",
    ),
    (
        "No free Worker name was found; try again.",
        "Boş bir Worker adı bulunamadı; tekrar deneyin.",
    ),
    ("No screenshots yet", "Henüz ekran görüntüsü yok"),
    ("No text found in the selection", "Seçimde metin bulunamadı"),
    ("None", "Yok"),
    (
        "None of the authorized accounts give you Workers access. Connect again and pick an account where you can use Workers on the Cloudflare consent page; if it persists, make sure the app's OAuth client is public.",
        "İzin verilen hesapların hiçbirinde Workers yetkiniz yok. Cloudflare izin sayfasında Workers kullanabildiğiniz hesabı seçerek yeniden bağlanın; sorun sürerse uygulamanın OAuth istemcisinin herkese açık (public) olduğundan emin olun.",
    ),
    (
        "Not active: {} Capture from the tray icon, or save to try again.",
        "Etkin değil: {} Bildirim alanı simgesinden yakalayın veya yeniden denemek için kaydedin.",
    ),
    (
        "Not active: {} This session captures with {}. Save to try again.",
        "Etkin değil: {} Bu oturumda {} ile yakalayabilirsiniz. Yeniden denemek için kaydedin.",
    ),
    ("Not connected", "Bağlı değil"),
    (
        "Not connected · The screenshot stays on this computer.",
        "Bağlantı kurulmadı · Ekran görüntüsü bu bilgisayarda kalır.",
    ),
    (
        "Not exported: the redaction is still running. Try again when it finishes.",
        "Dışa aktarılmadı: karartma sürüyor. Bitince yeniden deneyin.",
    ),
    (
        "Not installed. You can check again at any time.",
        "Kurulmadı. İstediğiniz zaman yeniden denetleyebilirsiniz.",
    ),
    ("Notify after saving", "Kaydedince bildir"),
    ("Numbered step", "Numaralı adım"),
    ("Numbered steps", "Numaralandır"),
    ("OK", "Tamam"),
    ("Off", "Kapalı"),
    ("Olive", "Zeytin yeşili"),
    ("On", "Açık"),
    (
        "Only releases signed by the publisher are installed. Installing restarts the app.",
        "Yalnızca yayıncı imzalı sürümler kurulur. Kurulum uygulamayı yeniden başlatır.",
    ),
    (
        "Only the connection of this computer is removed. The Worker {} stays in your Cloudflare account, and existing links stay online until they expire.\n\nTo manage the images again later, connect and choose this Worker. To take everything offline, choose Delete Worker instead, or delete the Worker in the Cloudflare dashboard.",
        "Yalnızca bu bilgisayarın bağlantısı kaldırılır. {} adresindeki Worker Cloudflare hesabınızda kalır ve mevcut bağlantılar süreleri dolana kadar açık kalır.\n\nGörselleri sonra yeniden yönetmek için bağlanıp bu Worker'ı seçin. Her şeyi yayından kaldırmak için bunun yerine “Worker'ı sil” düğmesini kullanın veya Worker'ı Cloudflare panelinden silin.",
    ),
    ("Open", "Aç"),
    ("Open image", "Görseli aç"),
    ("Orange", "Turuncu"),
    ("Paste failed", "Metin yapıştırma başarısız"),
    ("Pen", "Kalem"),
    ("Permission granted", "İzin alındı"),
    ("Pick color", "Renk seç"),
    ("Pin failed", "Sabitlenemedi"),
    ("Pin to screen", "Ekrana sabitle"),
    ("Pink", "Pembe"),
    ("Press keys · Esc cancels", "Tuşlara basın · Esc iptal"),
    ("Purple", "Mor"),
    ("Quit requested", "Çıkış istendi"),
    ("isolmaSS stays open", "isolmaSS açık kalıyor"),
    (
        "A pinned screenshot could not be saved. Save or close it, then quit again.",
        "Sabitlenen bir ekran görüntüsü kaydedilemedi. Görüntüyü kaydedin veya kapatın, ardından yeniden çıkın.",
    ),
    (
        "A pinned screenshot could not be saved. Save or close it to install.",
        "Sabitlenen bir ekran görüntüsü kaydedilemedi. Kurulum için görüntüyü kaydedin veya kapatın.",
    ),
    ("Close the open window first", "Önce açık pencereyi kapatın"),
    (
        "isolmaSS does this as soon as its open window is closed.",
        "isolmaSS, açık penceresi kapanır kapanmaz bunu yapacak.",
    ),
    ("Reading the text…", "Metin okunuyor…"),
    ("Recent screenshots", "Son ekran görüntüleri"),
    ("Record shortcut", "Kısayol ata"),
    ("Red", "Kırmızı"),
    ("Redact", "Karart"),
    ("Redact (opaque)", "Karart (opak)"),
    (
        "Redact emails and phone numbers",
        "E-posta ve telefonları karart",
    ),
    ("Redacted 1 item", "1 öğe karartıldı"),
    ("Redacted {} items", "{} öğe karartıldı"),
    ("Redo", "Yinele"),
    ("Refresh", "Yenile"),
    (
        "Release {} has no {} asset.",
        "{} sürümünde {} dosyası yok.",
    ),
    ("Retention (days)", "Saklama (gün)"),
    ("Save", "Kaydet"),
    ("Save as…", "Farklı kaydet…"),
    (
        "Save copied screenshots too",
        "Kopyalanan görüntüleri de kaydet",
    ),
    ("Save failed", "Kaydetme başarısız"),
    ("Save limits", "Sınırları kaydet"),
    ("Save password", "Şifreyi kaydet"),
    ("Save screenshot", "Ekran görüntüsünü kaydet"),
    (
        "Save your work first. After verification isolmaSS closes, installs the update and starts again. Continue?",
        "Önce çalışmanızı kaydedin. Doğrulamadan sonra isolmaSS kapanır, güncelleme kurulur ve uygulama yeniden başlatılır. Devam edilsin mi?",
    ),
    ("Saving", "Kayıt"),
    ("Saving limits…", "Sınırlar kaydediliyor…"),
    ("Screenshot saved", "Ekran görüntüsü kaydedildi"),
    (
        "Select a screen region first.",
        "Önce bir ekran bölgesi seçin.",
    ),
    (
        "Select an image in the list first.",
        "Önce listeden bir görsel seçin.",
    ),
    ("Select the whole monitor", "Monitörün tamamını seç"),
    ("All commands", "Tüm komutlar"),
    (
        "Screenshot editor. F10 lists all commands.",
        "Ekran görüntüsü düzenleyicisi. F10 tüm komutları listeler.",
    ),
    // The annotation that Tab selects, its position and how many there are.
    ("{}, {} of {}", "{}, {} / {}"),
    ("Select and move", "Seç ve taşı"),
    ("Select/move", "Seç/taşı"),
    (
        "Sending to the Worker in your Cloudflare account",
        "Cloudflare hesabınızdaki Worker'a gönderiliyor",
    ),
    ("Settings", "Ayarlar"),
    (
        "Settings cannot be saved because %APPDATA% is unavailable.",
        "%APPDATA% kullanılamadığı için ayarlar kaydedilemiyor.",
    ),
    (
        "Settings could not be loaded because %APPDATA% is unavailable.",
        "%APPDATA% kullanılamadığı için ayarlar yüklenemedi.",
    ),
    ("Settings recovered", "Ayarlar kurtarıldı"),
    (
        "Settings were invalid and have been reset. The original was preserved at {}.",
        "Ayarlar geçersizdi ve sıfırlandı. Özgün dosya {} konumunda saklandı.",
    ),
    (
        "Setup did not finish. Choose Continue with Cloudflare again.",
        "Kurulum tamamlanamadı. “Cloudflare ile devam et” düğmesine yeniden basın.",
    ),
    ("Sharing", "Paylaşım"),
    ("Shortcut", "Kısayol"),
    ("Shortcut conflict", "Kısayol çakışması"),
    ("Shortcut unavailable", "Kısayol kullanılamıyor"),
    (
        "Show or hide extra tools",
        "Diğer araçları göster veya gizle",
    ),
    (
        "Sign in to Cloudflare in the browser and grant permission. Nothing is uploaded meanwhile.",
        "Tarayıcıda Cloudflare'e giriş yapıp izin verin. Bu sırada hiçbir şey yüklenmez.",
    ),
    ("Skip this version", "Bu sürümü atla"),
    ("Snap to windows", "Pencerelere yapış"),
    (
        "Start isolmaSS whenever you sign in to Windows? You can switch this off in Settings › General.",
        "Windows oturumunu her açtığınızda isolmaSS başlatılsın mı? Bunu Ayarlar › Genel bölümünden kapatabilirsiniz.",
    ),
    ("Start with Windows", "Windows ile başlat"),
    ("Stop new uploads", "Yeni yüklemeleri durdur"),
    ("Stopped", "İşlem durdu"),
    ("System", "Sistem"),
    ("Teal", "Camgöbeği"),
    ("Text", "Metin"),
    ("Text background", "Metin arka planı"),
    ("Text copied", "Metin kopyalandı"),
    ("Text recognition failed", "Metin tanıma başarısız"),
    (
        "Text recognition is still running. Try again when it finishes.",
        "Metin tanıma sürüyor. Bitince yeniden deneyin.",
    ),
    (
        "The Cloudflare address changed. Connect this computer again before uploading.",
        "Cloudflare adresi değişti. Yüklemeden önce bu bilgisayarı yeniden bağlayın.",
    ),
    (
        "The Cloudflare address must be https:// and a host name, with nothing after it.",
        "Cloudflare adresi yalnızca https:// ve bir sunucu adından oluşmalıdır.",
    ),
    (
        "The Cloudflare address, keys or image password is invalid.",
        "Cloudflare adresi, anahtarları veya görsel şifresi geçersiz.",
    ),
    (
        "The Cloudflare connection closed before the upload finished.",
        "Cloudflare bağlantısı yükleme bitmeden kesildi.",
    ),
    (
        "The Cloudflare connection was cancelled.",
        "Cloudflare bağlantısı iptal edildi.",
    ),
    (
        "The Cloudflare operation was cancelled.",
        "Cloudflare işlemi iptal edildi.",
    ),
    (
        "The Cloudflare keys could not be opened for this Windows user: {}",
        "Cloudflare anahtarları bu Windows kullanıcısı için açılamadı: {}",
    ),
    (
        "The Cloudflare operation failed; see the message for details.",
        "Cloudflare işlemi başarısız; ayrıntılar açılan iletide.",
    ),
    (
        "The Cloudflare request has an invalid address or key.",
        "Cloudflare isteğinde geçersiz adres veya anahtar var.",
    ),
    (
        "The Cloudflare response contained key material and was ignored.",
        "Cloudflare yanıtı anahtar verisi içeriyordu; yanıt yok sayıldı.",
    ),
    (
        "The Cloudflare response ended early.",
        "Cloudflare yanıtı erken kesildi.",
    ),
    (
        "The Cloudflare response exceeds the safe size limit.",
        "Cloudflare yanıtı güvenli boyut sınırını aşıyor.",
    ),
    (
        "The Cloudflare sign-in timed out. Connect again.",
        "Cloudflare giriş süresi doldu. Yeniden bağlanın.",
    ),
    (
        "The disk is full. Free some space and try again.",
        "Disk dolu. Yer açıp yeniden deneyin.",
    ),
    (
        "The displays changed. The screenshot stays as it was taken.",
        "Ekran düzeni değişti. Ekran görüntüsü alındığı gibi kalır.",
    ),
    (
        "The folder cannot be reached. Check the drive or network, or choose another folder.",
        "Klasöre ulaşılamıyor. Sürücüyü veya ağı kontrol edin ya da başka bir klasör seçin.",
    ),
    (
        "The image could not be encoded (GDI+ status {}).",
        "Görüntü kodlanamadı (GDI+ durumu {}).",
    ),
    (
        "The JPEG quality must be between 1 and 100.",
        "JPEG kalitesi 1 ile 100 arasında olmalıdır.",
    ),
    (
        "The Windows option that opens the Snipping Tool with PrintScreen is off.",
        "Windows'un PrintScreen ile Ekran Alıntısı Aracı'nı açan seçeneği kapalı.",
    ),
    (
        "The Worker is installed in your account and paired with this computer. Its workers.dev address can take a few minutes to come online.",
        "Worker hesabınıza kuruldu ve bu bilgisayarla eşleştirildi. workers.dev adresinin etkinleşmesi birkaç dakika sürebilir.",
    ),
    (
        "The Worker is installed in your account and paired with this computer. Its workers.dev address can take a few minutes to come online; the upload is tried now, and if it fails, try again shortly.",
        "Worker hesabınıza kuruldu ve bu bilgisayarla eşleştirildi. workers.dev adresinin etkinleşmesi birkaç dakika sürebilir; yükleme şimdi denenecek, olmazsa biraz sonra tekrar deneyin.",
    ),
    (
        "The Worker was installed but the local connection could not be saved.",
        "Worker kuruldu ama yerel bağlantı kaydedilemedi.",
    ),
    (
        "The Worker was updated but the new version is not answering yet; press Refresh in a few seconds.",
        "Worker güncellendi ancak yeni sürüm henüz yanıt vermiyor; birkaç saniye sonra “Yenile” düğmesine basın.",
    ),
    (
        "The capture overlay could not be made visible.",
        "Yakalama katmanı görünür hâle getirilemedi.",
    ),
    (
        "The consent page opens in the browser. After granting permission, come back to this window; setup finishes here.",
        "İzin sayfası tarayıcıda açılır. İzin verdikten sonra bu pencereye dönün; kurulum burada tamamlanır.",
    ),
    (
        "The current settings are kept. {}",
        "Geçerli ayarlar korunuyor. {}",
    ),
    (
        "The delay must not exceed 5 seconds.",
        "Gecikme 5 saniyeyi aşmamalıdır.",
    ),
    (
        "The downloaded installer does not match its signed SHA-256 digest.",
        "İndirilen kurulum dosyası imzalı SHA-256 özetiyle eşleşmiyor.",
    ),
    (
        "The executable has an invalid version resource.",
        "Program dosyasının sürüm bilgisi geçersiz.",
    ),
    (
        "The executable has no valid version resource.",
        "Program dosyasında geçerli bir sürüm bilgisi yok.",
    ),
    (
        "The executable version signature is invalid.",
        "Program dosyasının sürüm imzası geçersiz.",
    ),
    (
        "The installed application version is invalid.",
        "Kurulu uygulamanın sürümü geçersiz.",
    ),
    (
        "The installer file version does not match the signed release.",
        "Kurulum dosyasının sürümü imzalı sürümle eşleşmiyor.",
    ),
    (
        "The installer is not in the trusted update staging folder.",
        "Kurulum dosyası güvenilir güncelleme klasöründe değil.",
    ),
    (
        "The key file has no folder.",
        "Anahtar dosyasının klasörü yok.",
    ),
    (
        "The line width must be between 1 and 64 pixels.",
        "Çizgi kalınlığı 1 ile 64 piksel arasında olmalıdır.",
    ),
    (
        "The link could not be opened in the browser.",
        "Bağlantı tarayıcıda açılamadı.",
    ),
    (
        "The link will stop working permanently. Continue?",
        "Bağlantı kalıcı olarak çalışmaz hâle gelecek. Devam edilsin mi?",
    ),
    (
        "The password for new uploads is stored protected on this computer.",
        "Yeni yüklemelerin şifresi bu bilgisayarda korumalı olarak saklanıyor.",
    ),
    (
        "The password needs at least 12 characters and at most 128 UTF-8 bytes; leave it empty for none.",
        "Şifre en az 12 karakter ve en fazla 128 UTF-8 bayt olmalı; isterseniz boş bırakın.",
    ),
    (
        "The previous shortcut is unavailable too: {}",
        "Önceki kısayol da kullanılamıyor: {}",
    ),
    (
        "The protected Cloudflare keys are invalid.",
        "Korumalı Cloudflare anahtarları geçersiz.",
    ),
    (
        "The protected key file has an invalid size.",
        "Korumalı anahtar dosyasının boyutu geçersiz.",
    ),
    (
        "The protected key file is damaged.",
        "Korumalı anahtar dosyası bozuk.",
    ),
    (
        "The release contains duplicate installers.",
        "Sürümde birden fazla kurulum dosyası var.",
    ),
    (
        "The release contains duplicate signatures.",
        "Sürümde birden fazla imza var.",
    ),
    (
        "The release installer has no valid SHA-256 digest.",
        "Sürümdeki kurulum dosyasının geçerli bir SHA-256 özeti yok.",
    ),
    (
        "The release tag is not a semantic version.",
        "Sürüm etiketi geçerli bir sürüm numarası değil.",
    ),
    (
        "The remembered update version is not valid.",
        "Kayıtlı güncelleme sürümü geçerli değil.",
    ),
    (
        "The required permissions were not granted on the Cloudflare consent screen ({}). Connect again and approve all permissions.",
        "Cloudflare izin ekranında gerekli izinler verilmedi ({}). Yeniden bağlanıp tüm izinleri onaylayın.",
    ),
    (
        "The running isolmaSS instance is still starting or is unresponsive. Try opening settings again.",
        "Çalışan isolmaSS örneği hâlâ açılıyor ya da yanıt vermiyor. Ayarları yeniden açmayı deneyin.",
    ),
    (
        "The screenshot buffer is smaller than its dimensions.",
        "Ekran görüntüsü arabelleği boyutlarından küçük.",
    ),
    (
        "The screenshot destination '{}' is not a directory.",
        "'{}' ekran görüntüsü hedefi bir klasör değil.",
    ),
    (
        "The screenshot dimensions are too large.",
        "Ekran görüntüsü boyutları çok büyük.",
    ),
    (
        "The screenshot or setup request exceeds the allowed size.",
        "Ekran görüntüsü veya kurulum isteği izin verilen boyutu aşıyor.",
    ),
    (
        "The screenshot selection is empty or invalid.",
        "Ekran görüntüsü seçimi boş veya geçersiz.",
    ),
    (
        "The screenshots folder is a file. Choose a folder.",
        "Ekran görüntüleri klasörü olarak bir dosya seçilmiş. Bir klasör seçin.",
    ),
    (
        "The screenshots folder must be a full path that starts with a drive or a network share.",
        "Ekran görüntüleri klasörü, bir sürücü veya ağ paylaşımıyla başlayan tam bir yol olmalıdır.",
    ),
    (
        "The selection changed meanwhile. Run the redaction again.",
        "Bu sırada seçim değişti. Karartmayı yeniden çalıştırın.",
    ),
    (
        "The settings file is damaged ({}) and could not be backed up: {}",
        "Ayarlar dosyası bozuk ({}) ve yedeklenemedi: {}",
    ),
    (
        "The settings file is damaged. A copy is at {}, but resetting the settings failed: {}",
        "Ayarlar dosyası bozuk. Bir kopyası {} konumunda, ancak ayarlar sıfırlanamadı: {}",
    ),
    (
        "The settings file is larger than 64 KiB.",
        "Ayarlar dosyası 64 KiB sınırını aşıyor.",
    ),
    (
        "The shortcut '{}' could not be registered: {}",
        "'{}' kısayolu kaydedilemedi: {}",
    ),
    (
        "The shortcut '{}' is already registered by Windows or another application.",
        "'{}' kısayolu Windows veya başka bir uygulama tarafından zaten kullanılıyor.",
    ),
    (
        "The shortcut is not supported. Record another one.",
        "Bu kısayol desteklenmiyor. Başka bir kısayol atayın.",
    ),
    (
        "The signed installer is ready. Save or close Settings; isolmaSS will install and reopen.",
        "İmzalı kurulum dosyası hazır. Ayarları kaydedin veya kapatın; isolmaSS kurulup yeniden açılacak.",
    ),
    (
        "The staged installer exceeds the allowed size.",
        "Hazırlanan kurulum dosyası izin verilen boyutu aşıyor.",
    ),
    (
        "The staged installer version differs from its signed release.",
        "Hazırlanan kurulum dosyasının sürümü imzalı sürümden farklı.",
    ),
    (
        "The staged update signature is unavailable: {}",
        "Hazırlanan güncellemenin imzası kullanılamıyor: {}",
    ),
    (
        "The startup registration changed while it was being read.",
        "Başlangıç kaydı okunurken değişti.",
    ),
    (
        "The update URL contains an unsupported host.",
        "Güncelleme adresi desteklenmeyen bir sunucu içeriyor.",
    ),
    (
        "The update metadata is invalid: {}",
        "Güncelleme bilgileri geçersiz: {}",
    ),
    (
        "The update redirect is invalid: {}",
        "Güncelleme yönlendirmesi geçersiz: {}",
    ),
    (
        "The update request exceeded its time limit.",
        "Güncelleme isteği süre sınırını aştı.",
    ),
    (
        "The update request failed: {}",
        "Güncelleme isteği başarısız oldu: {}",
    ),
    (
        "The update response exceeded {} bytes.",
        "Güncelleme yanıtı {} baytı aştı.",
    ),
    (
        "The update response is too large.",
        "Güncelleme yanıtı çok büyük.",
    ),
    (
        "The update server returned HTTP {}.",
        "Güncelleme sunucusu HTTP {} döndürdü.",
    ),
    (
        "The update signature does not match the pinned publisher key.",
        "Güncelleme imzası sabitlenmiş yayıncı anahtarıyla eşleşmiyor.",
    ),
    (
        "The virtual screen exceeds the supported pixel-buffer size.",
        "Sanal ekran desteklenen piksel arabelleği boyutunu aşıyor.",
    ),
    (
        "The virtual screen has no capturable area.",
        "Sanal ekranda yakalanabilir alan yok.",
    ),
    (
        "The window closes as soon as the running Cloudflare step has ended…",
        "Süren Cloudflare adımı biter bitmez pencere kapanacak…",
    ),
    ("Theme", "Tema"),
    (
        "There are more than 200 Cloudflare accounts; the list limit for safe account selection was exceeded.",
        "200'den fazla Cloudflare hesabı var; güvenli hesap seçimi için liste sınırı aşıldı.",
    ),
    (
        "This computer's Worker ({}) is not in the accounts allowed on the Cloudflare page ({}). Try again and allow the account that owns it.",
        "Bu bilgisayarın Worker'ı ({}) Cloudflare sayfasında izin verilen hesaplarda değil ({}). Yeniden deneyin ve Worker'ın bulunduğu hesaba izin verin.",
    ),
    (
        "Could not look up this computer's Worker on Cloudflare ({}).",
        "Bu bilgisayarın Worker'ı Cloudflare'de aranamadı ({}).",
    ),
    ("This version was skipped.", "Bu sürüm atlandı."),
    (
        "Today: uploads {} · views {}\r\nThis month: uploads {} · views {}\r\nActive images: {} · {} MB\r\nWatch your Cloudflare account's overall usage in its dashboard.",
        "Bugün: {} yükleme · {} görüntülenme\r\nBu ay: {} yükleme · {} görüntülenme\r\nEtkin görsel: {} · {} MB\r\nCloudflare hesabınızın genel kullanımını kendi panelinizden izleyin.",
    ),
    (
        "Too many update redirects.",
        "Çok fazla güncelleme yönlendirmesi.",
    ),
    ("Tools", "Araçlar"),
    ("Total storage (MB)", "Toplam depolama alanı (MB)"),
    ("Try again", "Tekrar dene"),
    ("Turn off in Windows", "Windows'ta kapat"),
    ("Turn on in Windows", "Windows'ta aç"),
    ("Undo", "Geri al"),
    (
        "Unexpected release information URL.",
        "Sürüm bilgisi adresi beklenmedik.",
    ),
    (
        "Unexpected staged installer filename.",
        "Hazırlanan kurulum dosyasının adı beklenmedik.",
    ),
    (
        "Unrecognized Cloudflare callback path.",
        "Cloudflare geri çağırma yolu tanınmıyor.",
    ),
    (
        "Unsupported Cloudflare content type.",
        "Desteklenmeyen Cloudflare içerik türü.",
    ),
    ("Update Worker", "Worker'ı güncelle"),
    ("Update check failed", "Güncelleme denetlenemedi"),
    (
        "Update downloads must use HTTPS.",
        "Güncelleme indirmeleri HTTPS kullanmalı.",
    ),
    ("Update in progress", "Güncelleme sürüyor"),
    (
        "Update operation cancelled.",
        "Güncelleme işlemi iptal edildi.",
    ),
    ("Update ready", "Güncelleme hazır"),
    ("Updates", "Güncellemeler"),
    (
        "Updating the Worker; keep this window open…",
        "Worker güncelleniyor; pencereyi kapatmayın…",
    ),
    (
        "Cloudflare did not delete the Worker ({}).",
        "Cloudflare Worker'ı silmedi ({}).",
    ),
    (
        "Could not read the list of Workers in the Cloudflare account.",
        "Cloudflare hesabındaki Worker listesi okunamadı.",
    ),
    (
        "The Worker {} is no longer in the Cloudflare account “{}”. Choose Disconnect, then connect again to set up a new one.",
        "{} adlı Worker artık “{}” Cloudflare hesabında yok. “Bağlantıyı kaldır” düğmesine basın, ardından yenisini kurmak için yeniden bağlanın.",
    ),
    (
        "The Worker may have new keys already. Its images and settings are unchanged; try once more to finish.",
        "Worker'ın anahtarları değişmiş olabilir. Görselleri ve ayarları olduğu gibi duruyor; tamamlamak için yeniden deneyin.",
    ),
    (
        "The Worker was not changed.",
        "Worker'da değişiklik yapılmadı.",
    ),
    (
        "The Worker keeps its code, keys, images and settings, but its workers.dev address is switched on.",
        "Worker'ın kodu, anahtarları, görselleri ve ayarları değişmedi; ancak workers.dev adresi açık durumda.",
    ),
    (
        "It is not known whether the Worker was deleted. This computer stays connected to it; choose Delete Worker again to make sure.",
        "Worker'ın silinip silinmediği bilinmiyor. Bu bilgisayarın bağlantısı duruyor; emin olmak için yeniden “Worker'ı sil” düğmesine basın.",
    ),
    (
        "The Worker and its images are still there, and this computer stays connected to it.",
        "Worker ve görselleri yerinde duruyor; bu bilgisayarın bağlantısı da sürüyor.",
    ),
    (
        "Looking for existing Workers in {}…",
        "{} hesabındaki mevcut Worker'lar aranıyor…",
    ),
    ("{} · Choose the Worker", "{} · Worker'ı seçin"),
    (
        "{} already has a Worker of isolmaSS. Reconnect to it to manage its images, or create a new one.",
        "{} hesabında isolmaSS'e ait bir Worker var. Görsellerini yönetmek için ona yeniden bağlanın veya yeni bir Worker oluşturun.",
    ),
    (
        "Reconnecting keeps the Worker's images, links and settings and gives it new keys for this computer. Another computer that uses the same Worker loses access to it.",
        "Yeniden bağlanınca Worker'ın görselleri, bağlantıları ve ayarları kalır; Worker bu bilgisayar için yeni anahtarlar alır. Aynı Worker'ı kullanan başka bir bilgisayar erişimini kaybeder.",
    ),
    (
        "If you use a password for new uploads, set it again afterwards in Cloudflare › Connection: this computer cannot read it, and until then new uploads have none.",
        "Yeni yüklemeler için parola kullanıyorsanız sonrasında Cloudflare › Bağlantı bölümünden yeniden belirleyin: Bu bilgisayar parolayı okuyamıyor ve o zamana kadar yeni yüklemeler parolasız olur.",
    ),
    (
        "New uploads have no password: anyone with the link can open the image. If you used a password before, set it again in Cloudflare › Connection.",
        "Yeni yüklemeler parolasız: Bağlantıya sahip olan herkes görseli açabilir. Daha önce parola kullandıysanız Cloudflare › Bağlantı bölümünden yeniden belirleyin.",
    ),
    (
        "The password for new uploads is deleted from this computer too. Set it again after you connect again.",
        "Yeni yüklemelerin parolası da bu bilgisayardan silinir. Yeniden bağlandıktan sonra parolayı tekrar belirleyin.",
    ),
    ("The connection is repaired.", "Bağlantı onarıldı."),
    ("Reconnect to this Worker", "Bu Worker'a yeniden bağlan"),
    ("Create a new Worker", "Yeni Worker oluştur"),
    ("{} · last changed {}", "{} · son değişiklik {}"),
    (
        "Replace the Worker's code?",
        "Worker'ın kodu değiştirilsin mi?",
    ),
    ("Replace", "Değiştir"),
    (
        "The Worker {} has version {}, but this isolmaSS brings the older version {}. Its images and settings stay, but what only the newer version can do stops working. To avoid that, choose Cancel and update isolmaSS first.",
        "{} adlı Worker'ın sürümü {}, bu isolmaSS ise daha eski olan {} sürümünü kuruyor. Görseller ve ayarlar kalır, ancak yalnızca yeni sürümde bulunan özellikler çalışmaz olur. Bunu önlemek için İptal'i seçin ve önce isolmaSS'i güncelleyin.",
    ),
    (
        "The version of the Worker {} could not be read. Its code is replaced with version {}, even if it is newer. Its images and settings stay.",
        "{} adlı Worker'ın sürümü okunamadı. Kodu, daha yeni olsa bile {} sürümüyle değiştirilir. Görseller ve ayarlar kalır.",
    ),
    (
        "Reconnecting to {}; keep this window open…",
        "{} adlı Worker'a yeniden bağlanılıyor; pencereyi kapatmayın…",
    ),
    (
        "The Workers in {} could not be listed, so a new one is created; keep this window open…",
        "{} hesabındaki Worker'lar listelenemediği için yenisi oluşturuluyor; pencereyi kapatmayın…",
    ),
    (
        "The Workers in your account could not be listed, so a new one was created. If you want to use an earlier one, disconnect and connect again.",
        "Hesabınızdaki Worker'lar listelenemediği için yenisi oluşturuldu. Önceki bir Worker'ı kullanmak isterseniz bağlantıyı kaldırıp yeniden bağlanın.",
    ),
    ("Repair connection", "Bağlantıyı onar"),
    (
        "This computer has no valid key for your Worker. Press Repair connection.",
        "Bu bilgisayarda Worker'ınız için geçerli bir anahtar yok. “Bağlantıyı onar” düğmesine basın.",
    ),
    (
        "The Worker {} gets new keys, which are stored on this computer. Its images, links and settings stay.\n\nA Worker accepts the keys of one computer only: another computer that uses this Worker loses access to it.",
        "{} adlı Worker yeni anahtarlar alır ve bunlar bu bilgisayarda saklanır. Görselleri, bağlantıları ve ayarları kalır.\n\nBir Worker yalnızca tek bir bilgisayarın anahtarlarını kabul eder: Bu Worker'ı kullanan başka bir bilgisayar erişimini kaybeder.",
    ),
    (
        "In the browser, authorize the account that holds the Worker; it then gets new keys for this computer.",
        "Tarayıcıda Worker'ın bulunduğu hesaba izin verin; Worker ardından bu bilgisayar için yeni anahtarlar alır.",
    ),
    (
        "Looking for the Worker of this computer…",
        "Bu bilgisayarın Worker'ı aranıyor…",
    ),
    (
        "The connection is not repaired; see the message for details.",
        "Bağlantı onarılamadı; ayrıntılar açılan iletide.",
    ),
    (
        "The connection is repaired, but the Worker does not answer yet. Press Refresh in a few minutes.",
        "Bağlantı onarıldı ancak Worker henüz yanıt vermiyor. Birkaç dakika sonra “Yenile” düğmesine basın.",
    ),
    ("Delete Worker", "Worker'ı sil"),
    ("Delete permanently", "Kalıcı olarak sil"),
    (
        "The Worker {} is deleted from your Cloudflare account, with all its images, settings and statistics. Every link to them stops working permanently.",
        "{} adlı Worker; tüm görselleri, ayarları ve istatistikleriyle birlikte Cloudflare hesabınızdan silinir. Bu görsellerin bağlantıları kalıcı olarak çalışmaz olur.",
    ),
    ("Images stored now: {}", "Şu an saklanan görsel sayısı: {}"),
    (
        "Cloudflare asks for your permission in the browser first.",
        "Cloudflare önce tarayıcıda izninizi ister.",
    ),
    (
        "In the browser, authorize the account that holds the Worker; it is deleted right after that. Close this window to cancel.",
        "Tarayıcıda Worker'ın bulunduğu hesaba izin verin; Worker hemen ardından silinir. Vazgeçmek için bu pencereyi kapatın.",
    ),
    (
        "Deleting the Worker; keep this window open…",
        "Worker siliniyor; pencereyi kapatmayın…",
    ),
    (
        "The connection stays; see the message for details.",
        "Bağlantı duruyor; ayrıntılar açılan iletide.",
    ),
    (
        "The Worker is deleted, but the connection of this computer is not removed yet. Press Disconnect.",
        "Worker silindi ancak bu bilgisayarın bağlantısı henüz kaldırılmadı. “Bağlantıyı kaldır” düğmesine basın.",
    ),
    ("Worker deleted", "Worker silindi"),
    (
        "The Worker and all its images are deleted, and this computer is disconnected.",
        "Worker ve tüm görselleri silindi; bu bilgisayarın bağlantısı da kaldırıldı.",
    ),
    ("Upload", "Yükle"),
    ("Upload and copy link", "Yükle ve bağlantıyı kopyala"),
    (
        "Upload with password or expiry",
        "Şifreyle veya süreli yükle",
    ),
    (
        "Upload with password or expiry…",
        "Şifreyle veya süreli yükle…",
    ),
    ("Password for this link", "Bu bağlantının şifresi"),
    ("Show", "Göster"),
    ("Hide", "Gizle"),
    (
        "Leave it empty to use the password you saved for new uploads.",
        "Yeni yüklemeler için kaydettiğiniz şifreyi kullanmak isterseniz boş bırakın.",
    ),
    (
        "Leave it empty to upload without a password.",
        "Şifresiz yüklemek için boş bırakın.",
    ),
    (
        "The password needs at least 12 characters and at most 128 UTF-8 bytes; leave it empty for the usual setting.",
        "Şifre en az 12 karakter ve en fazla 128 UTF-8 bayt olmalı; her zamanki ayar için boş bırakın.",
    ),
    ("Link expires", "Bağlantının süresi"),
    ("Link expires {}", "Bağlantının bitişi: {}"),
    ("As usual", "Her zamanki gibi"),
    ("As usual: after 1 day", "Her zamanki gibi: 1 gün sonra"),
    ("As usual: after {} days", "Her zamanki gibi: {} gün sonra"),
    ("After 1 hour", "1 saat sonra"),
    ("After 1 day", "1 gün sonra"),
    ("After 7 days", "7 gün sonra"),
    ("After 30 days", "30 gün sonra"),
    (
        "Asking your Worker which expiries it takes…",
        "Worker'ınızın kabul ettiği süreler soruluyor…",
    ),
    (
        "The link and the image are deleted then, or earlier when newer images push it out.",
        "Bağlantı ve görsel o zaman silinir; daha yeni görseller yerini alırsa daha erken de silinebilir.",
    ),
    (
        "Your Worker is too old for an expiry of its own. Choose Update Worker in Settings › Sharing › Manage connection.",
        "Worker'ınız eski olduğu için bu yüklemeye ayrı bir süre verilemiyor. Ayarlar › Paylaşım › Bağlantıyı yönet bölümünde “Worker'ı güncelle” düğmesine basın.",
    ),
    (
        "Your Worker did not answer, so only the usual expiry is available.",
        "Worker'ınız yanıt vermediği için yalnızca her zamanki süre kullanılabilir.",
    ),
    (
        "Expiry not applied: update your Worker first",
        "Süre uygulanmadı: önce Worker'ınızı güncelleyin",
    ),
    ("Upload failed", "Yüklenemedi"),
    (
        "Upload sends the screenshot to the Worker in your own Cloudflare account and copies the link. Images go to no other server.",
        "“Yükle” düğmesi ekran görüntüsünü kendi Cloudflare hesabınızdaki Worker'a gönderir ve bağlantıyı panoya kopyalar. Ekran görüntüleri başka bir sunucuya gitmez.",
    ),
    ("Uploaded", "Yüklendi"),
    ("Uploaded · link copied", "Yüklendi · bağlantı kopyalandı"),
    ("Uploading…", "Yükleniyor…"),
    (
        "Verification failed. Try the update again.",
        "Doğrulama başarısız. Güncellemeyi yeniden deneyin.",
    ),
    (
        "Verified. Save or close Settings to install.",
        "Doğrulandı. Kurulum için Ayarlar'ı kaydedin ya da kapatın.",
    ),
    (
        "Verifying the signed installer. isolmaSS restarts after installation.",
        "İmzalı kurulum doğrulanıyor. Kurulum sonrası isolmaSS yeniden başlatılır.",
    ),
    ("Version {} is ready", "{} sürümü hazır"),
    ("View warning (daily)", "Görüntüleme uyarısı (günlük)"),
    (
        "Viewing is never blocked; limits count this Worker only and do not guarantee the bill.",
        "Görüntüleme hiç engellenmez; sınırlar yalnızca bu Worker'ı sayar ve faturanın bu sınırda kalacağını garanti etmez.",
    ),
    ("Warn only", "Yalnızca uyar"),
    ("Warn/stop at (%)", "Uyarı/durdurma eşiği (%)"),
    ("White", "Beyaz"),
    (
        "Windows denied access to the folder. Check its permissions or choose another folder.",
        "Windows klasöre erişime izin vermedi. Klasörün izinlerini kontrol edin veya başka bir klasör seçin.",
    ),
    ("WinHTTP could not start: {}", "WinHTTP başlatılamadı: {}"),
    (
        "Windows SHA-256 failed: {}",
        "Windows SHA-256 hesaplaması başarısız oldu: {}",
    ),
    (
        "Windows could not create the PKCE digest: {}",
        "Windows PKCE özeti oluşturulamadı: {}",
    ),
    (
        "Windows could not finish drawing the captured screen.",
        "Windows yakalanan ekranı çizmeyi bitiremedi.",
    ),
    (
        "Windows could not generate a secure key: {}",
        "Windows güvenli anahtar üretemedi: {}",
    ),
    (
        "Windows could not generate a valid Cloudflare resource name; try again.",
        "Windows geçerli bir Cloudflare kaynak adı üretemedi; tekrar deneyin.",
    ),
    (
        "Windows could not launch the installer (code {}).",
        "Windows kurulum dosyasını başlatamadı (kod {}).",
    ),
    (
        "Windows could not open '{}'.",
        "Windows '{}' dosyasını açamadı.",
    ),
    (
        "Windows could not protect the Cloudflare keys: {}",
        "Windows Cloudflare anahtarlarını koruyamadı: {}",
    ),
    (
        "Windows could not select the screenshot bitmap.",
        "Windows ekran görüntüsü bit eşlemini seçemedi.",
    ),
    (
        "Windows did not allocate a usable screenshot bitmap.",
        "Windows kullanılabilir bir ekran görüntüsü bit eşlemi ayıramadı.",
    ),
    (
        "Windows has no text recognition language installed. Add a language under Settings › Time & language › Language & region.",
        "Windows'ta yüklü bir metin tanıma dili yok. Ayarlar › Zaman ve dil › Dil ve bölge bölümünden bir dil ekleyin.",
    ),
    (
        "Windows rejected the clipboard image: {}",
        "Windows pano görüntüsünü reddetti: {}",
    ),
    (
        "Windows returned an invalid protected key.",
        "Windows geçersiz korumalı anahtar döndürdü.",
    ),
    ("Worker update", "Worker güncellemesi"),
    (
        "Cloudflare did not enable the workers.dev address of the Worker.",
        "Cloudflare, Worker'ın workers.dev adresini etkinleştirmedi.",
    ),
    (
        "The workers.dev address of the Worker could not be enabled: {}",
        "Worker'ın workers.dev adresi etkinleştirilemedi: {}",
    ),
    (
        "The unfinished Worker was removed again; you can try once more.",
        "Yarım kalan Worker silindi; yeniden deneyebilirsiniz.",
    ),
    (
        "The unfinished Worker {} could not be removed. It holds no images; you can delete it in the Cloudflare dashboard.",
        "Yarım kalan {} Worker'ı silinemedi. İçinde görsel yok; Cloudflare panelinden silebilirsiniz.",
    ),
    (
        "Worker update available · Settings › Sharing",
        "Worker güncellemesi var · Ayarlar › Paylaşım",
    ),
    ("Yellow", "Sarı"),
    ("Yes", "Evet"),
    (
        "Your screenshots are uploaded only to the Worker in your own Cloudflare account. Nothing is sent until you connect.",
        "Ekran görüntüleriniz yalnızca kendi Cloudflare hesabınızdaki Worker'a yüklenir. Bağlanana kadar hiçbir ekran görüntüsü gönderilmez.",
    ),
    ("isolmaSS Settings", "isolmaSS Ayarları"),
    (
        "isolmaSS closes, installs the verified version and reopens.",
        "isolmaSS kapanır, doğrulanmış sürümü kurar ve yeniden açılır.",
    ),
    (
        "isolmaSS could not complete the operation",
        "isolmaSS işlemi tamamlayamadı",
    ),
    ("isolmaSS is up to date", "isolmaSS güncel"),
    ("isolmaSS upload", "isolmaSS yüklemesi"),
    (
        "isolmaSS will quit after the current capture or window closes.",
        "Geçerli yakalama veya pencere kapandıktan sonra isolmaSS sonlanacak.",
    ),
    (
        "isolmaSS will quit after the screenshot is saved.",
        "Ekran görüntüsü kaydedildikten sonra isolmaSS sonlanacak.",
    ),
    ("isolmaSS {} is ready", "isolmaSS {} hazır"),
    (
        "isolmaSS {} is the latest version.",
        "isolmaSS {} en güncel sürümdür.",
    ),
    (
        "isolmaSS · Checking for updates…",
        "isolmaSS · Güncellemeler denetleniyor…",
    ),
    (
        "isolmaSS · Downloading update…",
        "isolmaSS · Güncelleme indiriliyor…",
    ),
    (
        "{}\n\nThe screenshot stays on the screen. Right-click it to save it to another folder or to copy it.",
        "{}\n\nEkran görüntüsü ekranda duruyor. Başka bir klasöre kaydetmek veya kopyalamak için görüntüye sağ tıklayın.",
    ),
    (
        "{}\nUse {} instead for this session?",
        "{}\nBu oturumda bunun yerine {} kullanılsın mı?",
    ),
    (
        "{} Capture from the tray or choose another shortcut in Settings.",
        "{} Bildirim alanı simgesinden yakalayın veya Ayarlar'dan başka bir kısayol seçin.",
    ),
    (
        "{} Startup restoration also failed: {}",
        "{} Başlangıç kaydı da geri yüklenemedi: {}",
    ),
    (
        "{} Your computer could not resolve {}. Try again in a few seconds; if it persists, check the DNS servers of your network adapter (especially unreachable IPv6 DNS addresses).",
        "{} Bilgisayarınız {} adresini çözemedi. Birkaç saniye sonra tekrar deneyin; sürerse ağ bağdaştırıcınızdaki DNS sunucularını (özellikle erişilemeyen IPv6 DNS adreslerini) denetleyin.",
    ),
    (
        "{} also types a character, and no app receives that character while the shortcut is active. Record a shortcut with Ctrl, Alt or Win.",
        "{} aynı zamanda bir karakter yazar ve kısayol etkinken bu karakter hiçbir uygulamaya ulaşmaz. Ctrl, Alt veya Win içeren bir kısayol atayın.",
    ),
    ("{} image", "{} görüntüsü"),
    (
        "{} is in use. This session captures with {}.",
        "{} kullanılıyor. Bu oturumda {} ile yakalanacak.",
    ),
    (
        "{} is used by Windows or another app. The previous shortcut was kept; choose another key combination.",
        "{} Windows veya başka bir uygulama tarafından kullanılıyor. Eski kısayol korundu; başka bir tuş birleşimi seçin.",
    ),
    ("{} · {} KB · {} views{}", "{} · {} KB · {} görüntülenme{}"),
    ("{} · {} KB · {} view{}", "{} · {} KB · {} görüntülenme{}"),
    ("{}%", "%{}"),
    ("&Take screenshot", "&Ekran görüntüsü al"),
    ("&Settings", "&Ayarlar"),
    ("Screenshots &folder", "Ekran görüntüsü &klasörü"),
    ("Check for &updates", "Güncellemeleri &denetle"),
    ("Checking for &updates…", "Güncellemeler &denetleniyor…"),
    ("&Quit isolmaSS", "isolmaSS uygulamasından &çık"),
    (
        "isolmaSS — {} to capture",
        "isolmaSS — {} ile ekran görüntüsü alın",
    ),
    (
        "isolmaSS — click to capture",
        "isolmaSS — ekran görüntüsü için tıklayın",
    ),
    (
        "isolmaSS will quit after the upload finishes.",
        "Yükleme tamamlandıktan sonra isolmaSS sonlanacak.",
    ),
    ("Windows language", "Windows dili"),
    (
        "Windows opens its Snipping Tool with PrintScreen too. It can come up instead of isolmaSS, mainly over apps that run as administrator.",
        "Windows da PrintScreen ile kendi Ekran Alıntısı Aracı'nı açar. Özellikle yönetici olarak çalışan uygulamaların üzerinde isolmaSS yerine o açılabilir.",
    ),
    (
        "Applies at once. Cancel restores the previous language.",
        "Hemen uygulanır. İptal önceki dili geri getirir.",
    ),
    (
        "{} is reserved. Choose another shortcut.",
        "{} ayrılmış bir kısayoldur. Başka bir kısayol seçin.",
    ),
    ("{} · Change", "{} · Değiştir"),
    (
        "No uploads yet. Use Upload in the editor to share a screenshot.",
        "Henüz yüklenen görsel yok. Ekran görüntüsünü paylaşmak için düzenleyicide “Yükle” düğmesini kullanın.",
    ),
    (
        "Recent images · Double-click to open",
        "Son görseller · Açmak için çift tıklayın",
    ),
    (
        "{} of {} images · Double-click to open",
        "{} / {} görsel · Açmak için çift tıklayın",
    ),
    ("Load more", "Daha fazla"),
    ("Loading more images…", "Diğer görseller yükleniyor…"),
    ("Uploading… {}%", "Yükleniyor… %{}"),
    ("Finishing…", "Tamamlanıyor…"),
    ("Copied", "Kopyalandı"),
    ("Password-protected link", "Şifre korumalı bağlantı"),
    (
        "JPEG instead of PNG: the PNG was over {} MB",
        "PNG yerine JPEG: PNG {} MB sınırını aşıyordu",
    ),
    ("Upload cancelled", "Yükleme iptal edildi"),
    (
        "The screenshot is not uploaded, and it is not saved anywhere else.",
        "Ekran görüntüsü yüklenmedi ve başka hiçbir yerde kayıtlı değil.",
    ),
    (
        "The image may have reached your Worker all the same. Check Cloudflare › Images.",
        "Görsel yine de Worker'ınıza ulaşmış olabilir. Cloudflare › Görseller bölümünü denetleyin.",
    ),
    ("Could not delete the image", "Görsel silinemedi"),
    ("Image deleted", "Görsel silindi"),
    ("Its link no longer works.", "Bağlantısı artık çalışmıyor."),
    (
        "The link stops working at once, and the image is not kept on this computer unless you saved it. Continue?",
        "Bağlantı hemen çalışmaz hâle gelir ve kaydetmediyseniz görsel bu bilgisayarda da kalmaz. Devam edilsin mi?",
    ),
    (
        "Discard this screenshot?",
        "Bu ekran görüntüsü silinsin mi?",
    ),
    (
        "It was not uploaded, and it is not saved anywhere else.",
        "Yüklenmedi ve başka hiçbir yerde kayıtlı değil.",
    ),
    (
        "It is not saved on this computer, and it is not certain that it reached your Worker. Check Cloudflare › Images first.",
        "Bu bilgisayarda kayıtlı değil ve Worker'ınıza ulaşıp ulaşmadığı kesin değil. Önce Cloudflare › Görseller bölümünü denetleyin.",
    ),
    ("Discard", "Görüntüyü sil"),
    ("Link copied", "Bağlantı kopyalandı"),
    ("Go to the &pin", "Sabitlenen görüntüye &geç"),
    ("Go to the next &pin", "Sonraki sabitlenen görüntüye &geç"),
    ("Close &all pins", "&Tüm sabitlenenleri kapat"),
    (
        "It could not be saved, and it is not saved anywhere else.",
        "Kaydedilemedi ve başka hiçbir yerde kayıtlı değil.",
    ),
    (
        "A screenshot is being saved.",
        "Bir ekran görüntüsü kaydediliyor.",
    ),
    ("&Copy last link", "Son &bağlantıyı kopyala"),
    ("&Retry failed upload", "Başarısız &yüklemeyi tekrar dene"),
    (
        "A screenshot upload is in progress.",
        "Bir ekran görüntüsü yükleniyor.",
    ),
    (
        "This capture is {} MB even as JPEG, and an upload can be at most {} MB. Select a smaller region or lower the JPEG quality in Settings › Saving.",
        "Bu ekran görüntüsü JPEG olarak bile {} MB; bir yükleme en fazla {} MB olabilir. Daha küçük bir alan seçin veya Ayarlar › Kayıt bölümünde JPEG kalitesini düşürün.",
    ),
    (
        "This computer's key no longer matches your Worker. Choose Repair connection in Settings › Sharing › Manage connection.",
        "Bu bilgisayarın anahtarı artık Worker'ınızla eşleşmiyor. Ayarlar › Paylaşım › Bağlantıyı yönet bölümünde “Bağlantıyı onar” düğmesine basın.",
    ),
    (
        "This capture ({} MB) is larger than your Worker's per-image limit. Switch to JPEG in Settings › Saving or raise the limit in Cloudflare › Limits.",
        "Bu ekran görüntüsü ({} MB), Worker'ınızın görsel başına sınırından büyük. Ayarlar › Kayıt bölümünde JPEG'e geçin veya Cloudflare › Sınırlar bölümünden sınırı artırın.",
    ),
    (
        "Today's upload limit is reached. It resets at {}, or raise it in Cloudflare › Limits.",
        "Bugünkü yükleme sınırına ulaşıldı. Sınır saat {} itibarıyla sıfırlanır; dilerseniz Cloudflare › Sınırlar bölümünden artırabilirsiniz.",
    ),
    (
        "Your Worker's storage is full. Delete images in Cloudflare › Images or shorten retention.",
        "Worker'ınızın depolama alanı dolu. Cloudflare › Görseller bölümünden görselleri silin veya saklama süresini kısaltın.",
    ),
    (
        "Today's upload limit is reached, or your Worker's storage is full. The limit resets at {}; raise it in Cloudflare › Limits, or delete images in Cloudflare › Images.",
        "Bugünkü yükleme sınırına ulaşıldı ya da Worker'ınızın depolama alanı dolu. Sınır saat {} itibarıyla sıfırlanır; sınırı Cloudflare › Sınırlar bölümünden artırın veya Cloudflare › Görseller bölümünden görselleri silin.",
    ),
    (
        "Cloudflare is temporarily unavailable. Try again in a minute.",
        "Cloudflare geçici olarak kullanılamıyor. Bir dakika sonra yeniden deneyin.",
    ),
    (
        "You can close this tab and return to isolmaSS.",
        "Bu sekmeyi kapatıp isolmaSS'e dönebilirsiniz.",
    ),
    (
        "The update could not be downloaded. Check your connection and try again.",
        "Güncelleme indirilemedi. Bağlantınızı kontrol edip yeniden deneyin.",
    ),
    (
        "The update could not be saved. Check free disk space and folder access, then try again.",
        "Güncelleme kaydedilemedi. Boş disk alanını ve klasör erişimini kontrol edip yeniden deneyin.",
    ),
    ("isolmaSS {} is available", "isolmaSS {} kullanılabilir"),
    (
        "Click here for your options, or choose Check for updates in the tray menu later.",
        "Seçenekler için buraya tıklayın veya daha sonra bildirim alanı menüsünden Güncellemeleri denetle'yi seçin.",
    ),
    (
        "Click here to start it with Windows. Settings › General offers it at any time.",
        "Windows ile başlatmak için buraya tıklayın. Bu seçenek Ayarlar › Genel bölümünde her zaman var.",
    ),
    (
        "This portable copy does not update itself. The download page has the new portable ZIP and the release notes.",
        "Bu taşınabilir kopya kendini güncellemez. Yeni taşınabilir ZIP ve sürüm notları indirme sayfasındadır.",
    ),
    (
        "This shortcut is not active. Save to start it; until then, capture from the tray icon.",
        "Bu kısayol etkin değil. Etkinleştirmek için kaydedin; o zamana kadar bildirim alanı simgesinden yakalayın.",
    ),
    ("Open download page", "İndirme sayfasını aç"),
    ("Release notes", "Sürüm notları"),
    ("Could not open the release page", "Sürüm sayfası açılamadı"),
    ("isolmaSS is ready", "isolmaSS hazır"),
    (
        "Press {} to capture. isolmaSS waits in the notification area.",
        "Ekran görüntüsü almak için {} kısayolunu kullanın. isolmaSS bildirim alanında bekler.",
    ),
    ("Choose color…", "Renk seç…"),
    ("Line width…", "Çizgi kalınlığı…"),
    ("Cut failed", "Metin kesme başarısız"),
    (
        "On the Cloudflare page, allow the account that should host your Worker. If you have several accounts, allow only that one.",
        "Cloudflare sayfasında, Worker'ınızı barındıracak hesaba izin verin. Birden fazla hesabınız varsa yalnızca o hesaba izin verin.",
    ),
    (
        "On the Cloudflare page, allow the account that owns {}.",
        "Cloudflare sayfasında, {} adresine sahip olan hesaba izin verin.",
    ),
];
