# chmod: octal and symbolic modes change the mode bits (Unix; on NTFS see chmod_readonly).
# os: unix
touch f; chmod 600 f; stat -c %a f
chmod u+x f; stat -c %a f
chmod go+r,u-w f; stat -c %a f
chmod a=rx f; stat -c %a f
chmod -v 644 f
chmod -c 644 f
chmod -v u+x f
mkdir -p d/e; touch d/a d/e/b
chmod -R 700 d; stat -c '%a %n' d d/a d/e d/e/b
ls -l f | cut -c1-10
