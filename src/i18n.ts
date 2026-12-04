import { lang } from "./store";

// key: [Vietnamese, English]
const D: Record<string, [string, string]> = {
  "nav.dashboard": ["Tổng quan", "Overview"],
  "nav.disk": ["Ổ đĩa", "Disk"],
  "nav.automation": ["Tự động hoá", "Automation"],
  "nav.log": ["Nhật ký", "Activity"],
  "nav.settings": ["Cài đặt", "Settings"],
  "auto.label": ["Tự động tối ưu", "Auto-optimize"],
  "admin.on": ["Quyền quản trị", "Administrator"],
  "admin.off": ["Chạy với quyền quản trị", "Run as administrator"],
  "admin.hint": [
    "Cần quyền quản trị để quản lý dịch vụ và tiến trình của người dùng khác.",
    "Administrator rights are needed to manage services and other users' processes.",
  ],
  "loading": ["Đang lấy mẫu hệ thống…", "Sampling the system…"],

  "health.ok": ["Hệ thống ổn định", "System is healthy"],
  "health.busy": ["Đang chịu tải", "Under load"],
  "health.high": ["Tải cao", "Heavy load"],
  "health.critical": ["Quá tải", "Overloaded"],

  "tile.cpu": ["CPU", "CPU"],
  "tile.mem": ["Bộ nhớ (RAM)", "Memory (RAM)"],
  "tile.gpu": ["GPU", "GPU"],
  "tile.disk": ["Ổ đĩa (đọc/ghi)", "Disk I/O"],
  "tile.cores": ["{n} luồng xử lý", "{n} logical processors"],
  "tile.memsub": ["{used} / {total} · còn trống {free}", "{used} / {total} · {free} available"],
  "tile.commit": ["Đã cam kết {used} / {limit}", "Committed {used} / {limit}"],
  "tile.gpumem": ["Bộ nhớ GPU đang dùng {v}", "GPU memory in use {v}"],
  "tile.gpuna": ["Không đọc được bộ đếm GPU", "GPU counters unavailable"],
  "tile.procs": ["{p} tiến trình · {t} luồng", "{p} processes · {t} threads"],
  "tile.last3": ["3 phút gần nhất", "Last 3 minutes"],
  "tile.uptime": ["Máy đã chạy {v}", "Uptime {v}"],

  "tab.all": ["Tất cả", "All"],
  "tab.apps": ["Ứng dụng", "Apps"],
  "tab.background": ["Chạy nền", "Background"],
  "tab.system": ["Hệ thống", "System"],
  "search": ["Tìm tiến trình…", "Search processes…"],
  "col.name": ["Tên", "Name"],
  "col.risk": ["Rủi ro khi kết thúc", "Risk if ended"],
  "col.cpu": ["CPU", "CPU"],
  "col.mem": ["RAM", "Memory"],
  "col.gpu": ["GPU", "GPU"],
  "col.disk": ["Ổ đĩa", "Disk"],
  "empty": ["Không có tiến trình nào khớp.", "No matching processes."],
  "procs.n": ["{n} tiến trình", "{n} processes"],
  "this.app": ["WinPulse (ứng dụng này)", "WinPulse (this app)"],

  "risk.0": ["An toàn", "Safe"],
  "risk.1": ["Thấp", "Low"],
  "risk.2": ["Trung bình", "Medium"],
  "risk.3": ["Cao", "High"],
  "risk.4": ["Nghiêm trọng", "Critical"],
  "impact.0": ["Nhẹ", "Light"],
  "impact.1": ["Đáng kể", "Moderate"],
  "impact.2": ["Nặng", "Heavy"],
  "impact.3": ["Rất nặng", "Very heavy"],
  "impact.label": ["Mức chiếm dụng", "Resource impact"],

  "badge.fg": ["Đang dùng", "In use"],
  "badge.eco": ["Tiết kiệm", "Efficiency"],
  "badge.suspended": ["Tạm dừng", "Suspended"],
  "badge.suspicious": ["Vị trí bất thường", "Unusual location"],

  "insights.title": ["Phân tích", "Analysis"],
  "insights.none": [
    "Không có gì đáng lo. Không tiến trình nào chiếm dụng tài nguyên bất thường.",
    "Nothing to worry about. No process is using an unusual amount of resources.",
  ],
  "insights.view": ["Xem", "Inspect"],
  "top.title": ["Chiếm dụng nhiều nhất", "Top consumers"],
  "recent.title": ["Hoạt động gần đây", "Recent activity"],
  "recent.none": ["Chưa có hành động nào.", "No actions yet."],
  "recent.all": ["Xem tất cả", "View all"],

  "ins.mem.crit": [
    "RAM đã dùng {p}%. Windows đang phải nén bộ nhớ và ghi ra ổ đĩa, máy sẽ chậm rõ rệt.",
    "Memory is {p}% full. Windows is compressing and paging memory to disk; expect slowdowns.",
  ],
  "ins.mem.warn": ["RAM đã dùng {p}%. Còn ít bộ nhớ trống cho ứng dụng mới.", "Memory is {p}% full. Little headroom is left for new apps."],
  "ins.commit": [
    "Bộ nhớ cam kết đạt {p}% giới hạn. Ứng dụng có thể báo lỗi hết bộ nhớ.",
    "Committed memory is at {p}% of the limit. Apps may start failing with out-of-memory errors.",
  ],
  "ins.cpu": ["CPU đang ở mức {p}% liên tục.", "CPU has been sustained at {p}%."],
  "ins.g.mem": ["{name} đang dùng {v} RAM ({p}% tổng bộ nhớ){n}.", "{name} is using {v} of memory ({p}% of RAM){n}."],
  "ins.g.cpu": ["{name} dùng trung bình {p}% CPU trong nửa phút qua.", "{name} has averaged {p}% CPU over the last half minute."],
  "ins.g.gpu": ["{name} đang dùng {p}% GPU.", "{name} is using {p}% of the GPU."],
  "ins.g.n": [" qua {n} tiến trình", " across {n} processes"],
  "ins.suspicious": [
    "{name} mang tên một thành phần hệ thống nhưng chạy từ ngoài thư mục Windows. Hãy kiểm tra đường dẫn và chữ ký.",
    "{name} uses a system component's name but runs from outside the Windows folder. Check its path and signature.",
  ],
  "adv.safe": ["Có thể kết thúc an toàn.", "Safe to end."],
  "adv.low": ["Tiến trình nền, thường kết thúc được mà không ảnh hưởng.", "A background process; usually fine to end."],
  "adv.window": ["Hãy lưu công việc rồi đóng ứng dụng, hoặc đóng bớt tab/tài liệu.", "Save your work and close it, or close some tabs/documents."],
  "adv.medium": ["Cân nhắc trước khi kết thúc: công việc đang chạy sẽ bị dừng.", "Think before ending it: running work will stop."],
  "adv.system": [
    "Thành phần hệ thống, không nên kết thúc. Nếu kéo dài, hãy khởi động lại máy.",
    "A system component; do not end it. If this persists, restart the PC.",
  ],
  "adv.eco": ["Có thể chuyển sang chế độ tiết kiệm thay vì kết thúc.", "Consider efficiency mode instead of ending it."],

  "d.what": ["Đây là gì?", "What is this?"],
  "d.usage": ["Đang chiếm tài nguyên", "Resource usage"],
  "d.kill": ["Nếu kết thúc thì sao?", "What happens if you end it?"],
  "d.facts": ["Chi tiết", "Details"],
  "d.members": ["Các tiến trình thành phần", "Member processes"],
  "d.services": ["Dịch vụ đang chạy bên trong", "Services hosted inside"],
  "d.path": ["Đường dẫn", "Path"],
  "d.cmd": ["Dòng lệnh", "Command line"],
  "d.publisher": ["Nhà phát hành", "Publisher"],
  "d.product": ["Sản phẩm", "Product"],
  "d.sig": ["Chữ ký số", "Signature"],
  "d.sig.embedded": ["Hợp lệ (ký trong tệp)", "Valid (embedded)"],
  "d.sig.catalog": ["Hợp lệ (danh mục Windows)", "Valid (Windows catalog)"],
  "d.sig.none": ["Không có chữ ký hợp lệ", "No valid signature"],
  "d.sig.unknown": ["Không kiểm tra được", "Could not verify"],
  "d.started": ["Bắt đầu lúc", "Started"],
  "d.parent": ["Tiến trình cha", "Parent"],
  "d.window": ["Cửa sổ", "Window"],
  "d.priority": ["Độ ưu tiên", "Priority"],
  "d.threads": ["Luồng / handle", "Threads / handles"],
  "d.commit": ["Bộ nhớ cam kết", "Committed memory"],
  "d.ofTotal": ["{p}% tổng", "{p}% of total"],
  "d.avg": ["trung bình {p}%", "avg {p}%"],
  "d.close": ["Đóng", "Close"],
  "d.loading": ["Đang tải chi tiết…", "Loading details…"],
  "d.gone": ["Tiến trình này đã kết thúc.", "This process has ended."],
  "d.protected": [
    "Windows không cho phép đọc thông tin tiến trình này (tiến trình được bảo vệ hoặc cần quyền quản trị).",
    "Windows does not allow inspecting this process (protected, or administrator rights needed).",
  ],
  "d.reason.flag": ["Windows đánh dấu đây là tiến trình thiết yếu (critical).", "Windows flags this process as critical."],
  "d.reason.fg": ["Bạn đang dùng ứng dụng này.", "You are currently using this app."],

  "what.system": ["Thành phần của Windows, chạy từ thư mục hệ thống.", "A Windows component running from the system folder."],
  "what.service": ["Dịch vụ nền chạy dưới tài khoản hệ thống.", "A background service running under a system account."],
  "what.app": ["Ứng dụng do bạn hoặc một chương trình khác mở.", "An application started by you or by another program."],
  "what.bg": ["Tiến trình nền của một ứng dụng, không có cửa sổ.", "A background process of an application, with no window."],
  "what.self": [
    "Chính ứng dụng này. Giao diện dùng WebView2; khi đóng cửa sổ, phần giao diện được giải phóng và chỉ còn lõi giám sát rất nhẹ.",
    "This application. Its UI uses WebView2; closing the window frees the UI and leaves only the tiny monitoring core.",
  ],
  "what.by": ["Nhà phát hành: {c}.", "Publisher: {c}."],

  "kill.self": ["Đây là chính ứng dụng này. Dùng nút Thoát trong Cài đặt hoặc ở khay hệ thống.", "This is the app itself. Use Quit in Settings or in the tray."],
  "kill.4": [
    "Windows sẽ sập (màn hình xanh), đăng xuất hoặc khởi động lại ngay lập tức. Thao tác này bị chặn.",
    "Windows would crash (blue screen), log off or restart immediately. This action is blocked.",
  ],
  "kill.3": [
    "Thành phần hệ thống hoặc bảo mật. Kết thúc có thể làm mất tính năng (mạng, âm thanh, hiển thị) hoặc khiến Windows mất ổn định cho tới khi khởi động lại.",
    "A system or security component. Ending it can break features (network, audio, display) or leave Windows unstable until you restart.",
  ],
  "kill.2.window": ["Ứng dụng đang mở cửa sổ: mọi dữ liệu chưa lưu sẽ mất.", "This app has an open window: any unsaved data will be lost."],
  "kill.2.service": [
    "Dịch vụ nền: tính năng liên quan sẽ dừng cho tới khi dịch vụ chạy lại (thường tự động).",
    "A background service: the related feature stops until the service restarts (usually automatically).",
  ],
  "kill.2": ["Công việc đang chạy trong tiến trình này sẽ bị dừng đột ngột.", "Whatever this process is doing stops abruptly."],
  "kill.1": [
    "Tiến trình nền của ứng dụng. Thường an toàn; ứng dụng chính có thể mất một tính năng hoặc tự chạy lại nó.",
    "A background process of an app. Usually safe; the main app may lose a feature or simply restart it.",
  ],
  "kill.0": ["An toàn để kết thúc. Sẽ tự chạy lại khi cần.", "Safe to end. It restarts on demand."],

  "act.kill": ["Kết thúc", "End task"],
  "act.killAll": ["Kết thúc cả {n} tiến trình", "End all {n} processes"],
  "act.blocked": ["Đã chặn", "Blocked"],
  "act.efficiency": ["Chế độ tiết kiệm", "Efficiency mode"],
  "act.restore": ["Bỏ tiết kiệm", "Restore priority"],
  "act.trim": ["Thu hồi RAM", "Trim memory"],
  "act.suspend": ["Tạm dừng", "Suspend"],
  "act.resume": ["Tiếp tục", "Resume"],
  "act.exclude": ["Không tự động can thiệp", "Exclude from automation"],
  "act.excluded": ["Đã loại trừ khỏi tự động", "Excluded from automation"],
  "act.efficiency.tip": [
    "Hạ độ ưu tiên và bật EcoQoS: tiến trình vẫn chạy nhưng nhường CPU cho việc khác. Hoàn tác được.",
    "Lowers priority and enables EcoQoS: it keeps running but yields CPU to everything else. Reversible.",
  ],
  "act.trim.tip": [
    "Trả phần bộ nhớ đang nhàn rỗi về hệ thống. Tiến trình sẽ nạp lại khi cần nên có thể chậm đi trong giây lát.",
    "Hands idle memory back to the system. The process reloads what it needs, so it may stutter briefly.",
  ],
  "act.suspend.tip": [
    "Đóng băng tiến trình: không dùng CPU nhưng vẫn giữ RAM. Cửa sổ của nó sẽ không phản hồi cho tới khi Tiếp tục.",
    "Freezes the process: no CPU use, memory is kept. Its windows stop responding until resumed.",
  ],

  "confirm.title": ["Kết thúc {name}?", "End {name}?"],
  "confirm.n": ["{n} tiến trình sẽ bị kết thúc.", "{n} processes will be ended."],
  "confirm.ack": ["Tôi hiểu rủi ro và vẫn muốn kết thúc", "I understand the risk and still want to end it"],
  "confirm.shared.title": ["Nhóm này thuộc nhiều ứng dụng khác nhau", "This group belongs to several different apps"],
  "confirm.shared.webview2": [
    "WebView2 vẽ giao diện cho nhiều ứng dụng cùng lúc (Teams, Outlook, Widgets, các app cài thêm...). Kết thúc cả nhóm sẽ làm giao diện của TẤT CẢ các ứng dụng đó trắng hoặc sập, và việc chưa lưu trong đó có thể mất. Nếu chỉ một ứng dụng ngốn tài nguyên, hãy kết thúc chính ứng dụng đó, hoặc chỉ một tiến trình trong danh sách bên dưới.",
    "WebView2 draws the UI of many apps at once (Teams, Outlook, Widgets, other installed apps...). Ending the whole group blanks or crashes the UI of ALL of them, and unsaved work there may be lost. If one app is the heavy one, end that app instead, or a single process from the list below.",
  ],
  "confirm.cancel": ["Huỷ", "Cancel"],
  "confirm.irreversible": ["Không thể hoàn tác thao tác này.", "This cannot be undone."],

  "res.ok.kill": ["Đã kết thúc {name}.", "Ended {name}."],
  "res.ok.efficiency": ["Đã chuyển {name} sang chế độ tiết kiệm.", "{name} is now in efficiency mode."],
  "res.ok.restore": ["Đã khôi phục độ ưu tiên của {name}.", "Restored the priority of {name}."],
  "res.ok.trim": ["Đã thu hồi bộ nhớ nhàn rỗi của {name}.", "Trimmed idle memory of {name}."],
  "res.ok.suspend": ["Đã tạm dừng {name}.", "Suspended {name}."],
  "res.ok.resume": ["Đã tiếp tục {name}.", "Resumed {name}."],
  "res.partial": ["Thành công {ok}/{n} tiến trình. {err}", "{ok} of {n} processes succeeded. {err}"],
  "err.access_denied": ["Bị từ chối quyền truy cập. Hãy thử chạy với quyền quản trị.", "Access denied. Try running as administrator."],
  "err.gone": ["Tiến trình đã không còn.", "The process no longer exists."],
  "err.critical": ["Tiến trình thiết yếu của Windows, thao tác bị chặn.", "A critical Windows process; the action is blocked."],
  "err.self": ["Không thể thao tác lên chính ứng dụng này.", "Cannot act on this app itself."],
  "err.system": ["Thành phần hệ thống, thao tác bị chặn.", "A system component; the action is blocked."],
  "err.other": ["Thao tác thất bại ({code}).", "The action failed ({code})."],

  "au.title": ["Tự động tối ưu khi chạy nền", "Automatic optimization in the background"],
  "au.desc": [
    "Khi bật, ứng dụng theo dõi từ khay hệ thống và xử lý theo các luật bên dưới, kể cả khi cửa sổ này đã đóng.",
    "When on, the app watches from the system tray and acts on the rules below, even with this window closed.",
  ],
  "au.safety": ["Giới hạn an toàn (luôn áp dụng, không tắt được)", "Safety limits (always on, cannot be disabled)"],
  "au.s1": [
    "Không bao giờ đụng tới tiến trình có rủi ro Nghiêm trọng hoặc Cao, phần mềm bảo mật và chính ứng dụng này.",
    "Never touches Critical or High risk processes, security software, or this app.",
  ],
  "au.s2": ["Không bao giờ can thiệp vào ứng dụng bạn đang dùng (cửa sổ đang ở phía trước).", "Never interferes with the app you are using (the foreground window)."],
  "au.s3": [
    "Chỉ tự kết thúc những tiến trình bạn nêu đích danh trong luật, tối đa 3 lần mỗi phút.",
    "Only ends processes you name explicitly in a rule, at most 3 per minute.",
  ],
  "au.s4": [
    "Ứng dụng bị chuyển sang chế độ tiết kiệm sẽ được khôi phục ngay khi bạn chuyển sang dùng nó.",
    "An app put in efficiency mode is restored as soon as you switch to it.",
  ],
  "au.s5": ["Mọi hành động đều được ghi vào Nhật ký.", "Every action is recorded in Activity."],
  "au.rules": ["Luật", "Rules"],
  "au.add": ["Thêm luật", "Add rule"],
  "au.reset": ["Khôi phục luật mặc định", "Restore default rules"],
  "au.name": ["Tên luật", "Rule name"],
  "au.when": ["Khi", "When"],
  "au.exceeds": ["vượt", "exceeds"],
  "au.for": ["liên tục trong", "continuously for"],
  "au.seconds": ["giây", "seconds"],
  "au.scope": ["Áp dụng cho", "Applies to"],
  "au.then": ["Thì", "Then"],
  "au.targets": ["Tên tiến trình (cách nhau bằng dấu phẩy)", "Process names (comma separated)"],
  "au.targets.ph": ["vd: software_reporter_tool.exe, node.exe", "e.g. software_reporter_tool.exe, node.exe"],
  "au.pressure": ["Chỉ khi máy đang chịu tải (CPU ≥ 80% hoặc RAM ≥ 85%)", "Only while the system is under pressure (CPU ≥ 80% or RAM ≥ 85%)"],
  "au.cooldown": ["Nghỉ giữa hai lần", "Cooldown"],
  "au.delete": ["Xoá luật", "Delete rule"],
  "au.killNeedsTargets": [
    "Hành động Kết thúc chỉ chạy với những tiến trình được nêu tên ở trên. Tiến trình khác sẽ chỉ được thông báo.",
    "The End action only runs for the process names listed above. Anything else only triggers a notification.",
  ],
  "au.memNote": ["RAM được tính theo tổng của ứng dụng (mọi tiến trình cùng tên).", "Memory is summed per application (all processes sharing a name)."],
  "au.excl": ["Danh sách loại trừ", "Exclusions"],
  "au.excl.desc": ["Các luật sẽ không bao giờ đụng tới những tiến trình này.", "Rules never touch these processes."],
  "au.excl.ph": ["vd: obs64.exe, zoom.exe", "e.g. obs64.exe, zoom.exe"],
  "m.cpu": ["CPU của một tiến trình", "CPU of a process"],
  "m.mem": ["RAM của một ứng dụng", "Memory of an app"],
  "m.gpu": ["GPU của một tiến trình", "GPU of a process"],
  "sc.background": ["Tiến trình nền (không có cửa sổ)", "Background processes (no window)"],
  "sc.all": ["Mọi tiến trình trừ ứng dụng đang dùng", "Everything except the app in use"],
  "sc.targets": ["Chỉ các tiến trình nêu tên", "Only the named processes"],
  "a.notify": ["Chỉ thông báo", "Notify only"],
  "a.efficiency": ["Chuyển sang chế độ tiết kiệm", "Switch to efficiency mode"],
  "a.trim": ["Thu hồi RAM nhàn rỗi", "Trim idle memory"],
  "a.kill": ["Kết thúc tiến trình", "End the process"],
  "a.restore": ["Khôi phục độ ưu tiên", "Restore priority"],
  "a.suspend": ["Tạm dừng", "Suspend"],
  "a.resume": ["Tiếp tục", "Resume"],

  "log.title": ["Nhật ký hoạt động", "Activity log"],
  "log.clear": ["Xoá nhật ký", "Clear log"],
  "log.empty": ["Chưa có hành động nào được ghi lại.", "No actions recorded yet."],
  "log.time": ["Thời gian", "Time"],
  "log.source": ["Nguồn", "Source"],
  "log.proc": ["Tiến trình", "Process"],
  "log.action": ["Hành động", "Action"],
  "log.result": ["Kết quả", "Result"],
  "log.auto": ["Tự động", "Automatic"],
  "log.manual": ["Thủ công", "Manual"],
  "log.ok": ["Thành công", "Done"],
  "log.fail": ["Thất bại", "Failed"],
  "log.fgRestore": ["bạn chuyển sang dùng ứng dụng", "you switched to the app"],

  "a.clean": ["Dọn dẹp ổ đĩa", "Disk cleanup"],
  "err.not_allowed": ["Mục này không nằm trong danh sách được phép dọn.", "This item is not on the list of things that may be cleaned."],

  "dk.v.0": ["Bạn tự quyết", "Your call"],
  "dk.v.1": ["Dọn được", "Can clean"],
  "dk.v.2": ["Chuyển được", "Can move"],
  "dk.v.3": ["Thu nhỏ được", "Can shrink"],
  "dk.v.4": ["Giữ nguyên", "Leave alone"],
  "dk.vd.0": [
    "Dữ liệu của bạn hoặc thư mục chưa nhận diện được. Ứng dụng không gợi ý xoá; hãy tự xem.",
    "Your own data, or folders the app does not recognise. Nothing here is suggested for deletion; review it yourself.",
  ],
  "dk.vd.1": ["Xoá không mất dữ liệu; nhiều nhất là phải tải hoặc build lại.", "Removing these loses no data; at worst something is downloaded or built again."],
  "dk.vd.2": ["Dời sang ổ khác theo đúng cách thì mọi thứ vẫn chạy.", "Relocated the right way, everything keeps working."],
  "dk.vd.3": ["Không xoá hay dời được, nhưng giảm được bằng công cụ của Windows.", "Cannot be deleted or moved, but Windows tools can make it smaller."],
  "dk.vd.4": ["Xoá hoặc dời bằng tay sẽ gây lỗi Windows hoặc hỏng phần mềm.", "Deleting or moving these by hand breaks Windows or installed software."],
  "dk.free": ["Còn trống", "Free"],
  "dk.other": ["Không đo được", "Not measured"],
  "dk.other.d": [
    "Phần Windows không cho đọc (điểm khôi phục, thư mục của tài khoản khác) và dữ liệu quản lý của ổ đĩa.",
    "Areas Windows does not let the app read (restore points, other accounts' folders) plus file-system overhead.",
  ],
  "dk.pick": ["Chọn ổ đĩa để phân tích", "Choose a drive to analyse"],
  "dk.scope": ["Phạm vi quét", "Scan scope"],
  "dk.scope.hint": ["Bấm vào một cấp để quay lên cấp đó", "Click a level to go back up to it"],
  "dk.pickFolder": ["Chọn thư mục…", "Choose folder…"],
  "dk.scanHere": ["Phân tích riêng thư mục này", "Analyse this folder only"],
  "dk.badTarget": [
    "Không quét được vị trí này. Hãy chọn một thư mục trên ổ đĩa cố định của máy.",
    "This location cannot be scanned. Choose a folder on a fixed local drive.",
  ],
  "dk.folderTotal": ["Thư mục này chiếm {v} · {p}% dung lượng đã dùng của ổ {d}", "This folder holds {v} · {p}% of the used space on {d}"],
  "dk.system": ["Ổ hệ thống", "System drive"],
  "dk.freeOf": ["Trống {free} / {total}", "{free} free of {total}"],
  "dk.scan": ["Phân tích {d}", "Analyse {d}"],
  "dk.rescan": ["Quét lại {d}", "Scan {d} again"],
  "dk.cancel": ["Dừng", "Stop"],
  "dk.scanning": ["Đang quét {d} — {n} tệp, {v}", "Scanning {d} — {n} files, {v}"],
  "dk.cancelled": ["Đã dừng quét.", "Scan stopped."],
  "dk.failed": ["Không quét được ổ đĩa này.", "This drive could not be scanned."],
  "dk.intro": [
    "Ứng dụng đo toàn bộ ổ đĩa rồi cho biết: phần nào dọn được, phần nào chuyển sang ổ khác được, phần nào thu nhỏ được và phần nào tuyệt đối không nên đụng. Việc quét chỉ chạy khi bạn bấm nút, ở mức ưu tiên thấp, và không xoá gì.",
    "The app measures the whole drive, then tells you what can be cleaned, what can move to another drive, what can be shrunk and what must not be touched. Scanning runs only when you ask, at low priority, and deletes nothing.",
  ],
  "dk.intro.admin": [
    "Không có quyền quản trị thì một số thư mục hệ thống không đọc được và sẽ nằm trong phần “Không đo được”.",
    "Without administrator rights some system folders cannot be read and end up under “Not measured”.",
  ],
  "dk.meta": ["{n} tệp · quét trong {s} giây", "{n} files · scanned in {s} s"],
  "dk.denied": ["{n} thư mục không đọc được", "{n} folders could not be read"],
  "dk.over": [
    "Tổng đo được lớn hơn dung lượng đã dùng vì Windows dùng liên kết cứng (một tệp hiện ở nhiều nơi). Thanh trên đã được quy đổi theo tỷ lệ.",
    "The measured total exceeds the used space because Windows uses hard links (one file shown in several places). The bar is scaled to fit.",
  ],
  "dk.tab.plan": ["Phương án", "Plan"],
  "dk.tab.tree": ["Cây thư mục", "Folder tree"],
  "dk.tab.files": ["Tệp lớn nhất", "Largest files"],
  "dk.plan.none": ["Không tìm thấy mục nào thuộc nhóm này.", "Nothing found in this group."],
  "dk.items": ["{n} vị trí", "{n} locations"],
  "dk.moreItems": ["và {n} vị trí nhỏ hơn không liệt kê", "and {n} smaller locations not listed"],
  "dk.col.name": ["Tên", "Name"],
  "dk.col.size": ["Dung lượng", "Size"],
  "dk.col.share": ["So với thư mục cha", "Share of parent"],
  "dk.col.files": ["Số tệp", "Files"],
  "dk.col.mod": ["Sửa lần cuối", "Modified"],
  "dk.col.verdict": ["Kết luận", "Verdict"],
  "dk.nfiles": ["{n} tệp", "{n} files"],
  "dk.rest": ["Tệp lẻ và mục nhỏ", "Loose files and small items"],
  "dk.unreadable": ["Không đọc được", "Unreadable"],
  "dk.capped": ["Chỉ hiện 400 mục lớn nhất.", "Only the 400 largest items are shown."],
  "dk.sel.none": [
    "Chọn một mục trong Phương án hoặc một thư mục trong cây để xem đó là gì, xử lý thế nào và rủi ro ra sao.",
    "Select an item in the plan or a folder in the tree to see what it is, what to do with it, and the risk.",
  ],
  "dk.what": ["Đây là gì và xử lý thế nào", "What it is and what to do"],
  "dk.inside": ["Bên trong chứa", "What is inside"],
  "dk.where": ["Vị trí", "Locations"],
  "dk.cmd": ["Lệnh", "Command"],
  "dk.copy": ["Sao chép lệnh", "Copy command"],
  "dk.copied": ["Đã sao chép lệnh.", "Command copied."],
  "dk.reveal": ["Mở trong File Explorer", "Show in File Explorer"],
  "dk.risk.do": ["Rủi ro khi thực hiện", "Risk of doing it"],
  "dk.risk.del": ["Mức hư hại nếu xoá", "Damage if deleted"],
  "dk.needAdmin": [
    "Cần quyền quản trị. Hãy bấm “Chạy với quyền quản trị” ở góc trên rồi quét lại.",
    "Administrator rights required. Use “Run as administrator” at the top, then scan again.",
  ],
  "dk.guideOnly": ["Ứng dụng chỉ hướng dẫn, không tự thực hiện bước này.", "The app only guides you here; it does not perform this step itself."],
  "dk.inherit": ["Thuộc về: {name}", "Part of: {name}"],
  "dk.unknown": ["Chưa nhận diện", "Not recognised"],
  "dk.selectAll": ["Chọn để dọn", "Select for cleaning"],
  "dk.picked": ["Đã chọn {n} mục · khoảng {v}", "{n} selected · about {v}"],
  "dk.picked.none": ["Chưa chọn mục nào để dọn.", "Nothing selected for cleaning."],
  "dk.clean": ["Dọn mục đã chọn", "Clean selected"],
  "dk.cleaned": ["Đã dọn", "Cleaned"],
  "dk.freed": ["thu hồi {v}", "freed {v}"],
  "dk.confirm.title": ["Dọn {n} mục, khoảng {v}?", "Clean {n} items, about {v}?"],
  "dk.confirm.note": [
    "Tệp bị xoá hẳn, không qua Thùng rác. Tệp đang được dùng sẽ được bỏ qua.",
    "Files are deleted permanently, not sent to the Recycle Bin. Files in use are skipped.",
  ],
  "dk.confirm.ack": ["Tôi đã đọc hậu quả của từng mục và vẫn muốn dọn", "I have read what each item costs and still want to clean"],
  "dk.job.running": ["Đang dọn… {i}/{n} mục", "Cleaning… item {i} of {n}"],
  "dk.job.stopping": ["Đang dừng…", "Stopping…"],
  "dk.job.finished": ["Đã dọn xong", "Cleaning finished"],
  "dk.job.stopped": ["Đã dừng giữa chừng", "Stopped part-way"],
  "dk.job.freed": ["Đã thu hồi", "Freed"],
  "dk.job.removed": ["Tệp đã xoá", "Files deleted"],
  "dk.job.skipped": ["Bỏ qua", "Skipped"],
  "dk.job.kept": ["Giữ lại", "Kept"],
  "dk.job.time": ["Thời gian", "Time"],
  "dk.job.now": ["Đang xoá", "Deleting"],
  "dk.job.waiting": ["Đang chờ", "Waiting"],
  "dk.job.nFiles": ["{n} tệp", "{n} files"],
  "dk.job.nSkipped": ["bỏ qua {n} tệp đang dùng / thiếu quyền", "{n} skipped (in use / no permission)"],
  "dk.job.nKept": ["giữ {n} tệp mới trong 24 giờ", "{n} kept (newer than 24 hours)"],
  "dk.job.stop": ["Dừng dọn", "Stop cleaning"],
  "dk.job.close": ["Đóng", "Close"],
  "dk.job.stopNote": [
    "Dừng chỉ ngăn xoá tiếp; những tệp đã xoá không khôi phục được.",
    "Stopping only prevents further deletion; files already deleted cannot be restored.",
  ],
  "dk.job.recycle": ["Đang làm trống Thùng rác — Windows không báo tiến độ cho bước này.", "Emptying the Recycle Bin — Windows reports no progress for this step."],
  "dk.job.err.cancelled": ["Chưa dọn (đã dừng)", "Not cleaned (stopped)"],
  "dk.job.err.partial": ["Dọn dở (đã dừng)", "Partly cleaned (stopped)"],
  "dk.job.err.gone": ["Không còn tồn tại", "No longer exists"],
  "dk.job.err.access_denied": ["Không xoá được: đang dùng hoặc thiếu quyền", "Could not delete: in use or no permission"],
  "dk.job.err.not_allowed": ["Bị từ chối: không nằm trong danh sách được phép dọn", "Refused: not on the list of cleanable locations"],
  "dk.job.err.failed": ["Thất bại", "Failed"],
  "dk.job.busy": ["Một lượt dọn khác đang chạy.", "Another clean is still running."],
  "dk.done": ["Đã thu hồi {v}.", "Freed {v}."],
  "dk.done.skipped": [" Bỏ qua {n} tệp đang dùng hoặc không đủ quyền.", " Skipped {n} files in use or without permission."],
  "dk.done.kept": [" Giữ lại {n} tệp mới tạo trong 24 giờ.", " Kept {n} files newer than 24 hours."],
  "dk.stale": ["Số liệu chưa tính phần vừa dọn ({v}).", "The figures do not reflect what was just cleaned ({v})."],

  "set.general": ["Chung", "General"],
  "set.lang": ["Ngôn ngữ", "Language"],
  "set.theme": ["Giao diện", "Theme"],
  "set.theme.system": ["Theo hệ thống", "System"],
  "set.theme.dark": ["Tối", "Dark"],
  "set.theme.light": ["Sáng", "Light"],
  "set.autostart": ["Khởi động cùng Windows (chạy nền)", "Start with Windows (in the background)"],
  "set.autostart.d": ["Ứng dụng khởi động thẳng vào khay hệ thống, không mở cửa sổ.", "Starts straight into the system tray without opening a window."],
  "set.tray": ["Đóng cửa sổ thì tiếp tục chạy nền", "Keep running in the tray when the window is closed"],
  "set.tray.d": [
    "Khi cửa sổ đóng, toàn bộ phần giao diện được giải phóng khỏi bộ nhớ. Chỉ còn lõi giám sát.",
    "Closing the window frees the whole UI from memory. Only the monitoring core remains.",
  ],
  "set.notif": ["Thông báo khi tự động xử lý", "Notify on automatic actions"],
  "set.perf": ["Hiệu năng của chính ứng dụng", "This app's own footprint"],
  "set.active": ["Tần suất cập nhật khi mở cửa sổ", "Refresh rate while the window is open"],
  "set.bg": ["Tần suất kiểm tra khi chạy nền", "Check interval in the background"],
  "set.every": ["Mỗi {n} giây", "Every {n} s"],
  "set.perf.d": [
    "Chu kỳ dài hơn thì ứng dụng dùng ít CPU hơn. Khi chạy nền mà tắt tự động tối ưu, ứng dụng không quét tiến trình.",
    "Longer intervals mean less CPU for this app. In the background with auto-optimize off, processes are not scanned at all.",
  ],
  "set.self": ["Ứng dụng này đang dùng", "This app is using"],
  "set.quit": ["Thoát hẳn ứng dụng", "Quit the app"],
  "set.version": ["Phiên bản {v}", "Version {v}"],
};

export function t(key: string, params?: Record<string, string | number>): string {
  const e = D[key];
  let s = e ? e[lang.value === "en" ? 1 : 0] : key;
  if (params) for (const k in params) s = s.replace(`{${k}}`, String(params[k]));
  return s;
}

export function fmtBytes(b: number): string {
  if (b >= 1073741824) return (b / 1073741824).toFixed(b >= 10737418240 ? 0 : 1) + " GB";
  if (b >= 1048576) return Math.round(b / 1048576) + " MB";
  if (b >= 1024) return Math.round(b / 1024) + " KB";
  return b + " B";
}

export function fmtRate(b: number): string {
  if (b < 1024) return "0";
  if (b >= 1048576) return (b / 1048576).toFixed(1) + " MB/s";
  return Math.round(b / 1024) + " KB/s";
}

export function fmtPct(v: number): string {
  if (v < 0.05) return "0%";
  return (v < 10 ? v.toFixed(1) : Math.round(v).toString()) + "%";
}

export function fmtDuration(sec: number): string {
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const en = lang.value === "en";
  if (d > 0) return en ? `${d}d ${h}h` : `${d} ngày ${h} giờ`;
  if (h > 0) return en ? `${h}h ${m}m` : `${h} giờ ${m} phút`;
  return en ? `${m}m` : `${m} phút`;
}

export function fmtDate(ms: number): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleDateString(lang.value === "en" ? "en-GB" : "vi-VN", { day: "2-digit", month: "2-digit", year: "numeric" });
}

export function fmtNum(n: number): string {
  return n.toLocaleString(lang.value === "en" ? "en-GB" : "vi-VN");
}

export function fmtTime(ms: number, withDate = false): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString(lang.value === "en" ? "en-GB" : "vi-VN", { hour12: false });
  if (!withDate) return time;
  return d.toLocaleDateString(lang.value === "en" ? "en-GB" : "vi-VN", { day: "2-digit", month: "2-digit" }) + " " + time;
}
